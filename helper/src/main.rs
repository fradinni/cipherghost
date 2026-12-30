//! Privileged helper for the CyberGhost VPN Linux GUI.
//!
//! The GUI runs unprivileged. Every operation that needs root (connecting,
//! disconnecting, account setup, kill switch) goes through this binary, which is
//! started with `pkexec` and authorised by the polkit policy
//! `org.cgvpn.gui.helper`.
//!
//! The helper only ever executes the CyberGhost CLI installed at
//! `/usr/local/cyberghost/cyberghostvpn` (root owned) with a fixed, validated set
//! of arguments, plus `nft` for the kill switch. Output is relayed line by line
//! on stdout; lines starting with `@@` are machine readable status lines for the
//! GUI, every other line is CLI output.

use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const CLI_PATH: &str = "/usr/local/cyberghost/cyberghostvpn";
const RUN_DIR: &str = "/run/cyberghost-vpn-gui";
const KS_MARKER: &str = "/run/cyberghost-vpn-gui/killswitch";
const KS_TABLE: &str = "cgvpn_killswitch";
const WG_IFACE: &str = "cyberghost";
const SAFE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const LOG_ROOT: &str = "/var/log/cyberghost";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(msg) => {
            emit(&format!("@@RESULT fail {msg}"));
            1
        }
    };
    let _ = io::stdout().flush();
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<i32, String> {
    let command = args.first().map(String::as_str).unwrap_or("help");

    if command == "version" || command == "--version" {
        emit(&format!("@@VERSION {VERSION}"));
        return Ok(0);
    }
    if command == "help" || command == "--help" {
        println!(
            "cyberghost-vpn-helper {VERSION}\n\nUsage (through pkexec):\n  \
             connect --protocol openvpn|wireguard [--transport udp|tcp] [--type traffic|streaming|torrent]\n          \
             [--service NAME] --country CC [--city NAME] [--server NAME] [--killswitch] [--allow-lan]\n  \
             disconnect\n  killswitch-off\n  login            (username and password on stdin, one per line)\n  \
             status\n  version"
        );
        return Ok(0);
    }

    if unsafe { libc::geteuid() } != 0 {
        return Err("the helper must run as root (it is started through pkexec)".into());
    }
    // Never let a caller-controlled umask weaken the files the CLI creates.
    unsafe { libc::umask(0o022) };

    let caller = Caller::detect()?;

    match command {
        "connect" => connect(&caller, &args[1..]),
        "disconnect" => disconnect(&caller),
        "killswitch-off" => {
            killswitch_remove();
            if !vpn_up() {
                repair_network();
            }
            emit("@@KILLSWITCH off");
            emit("@@RESULT ok");
            Ok(0)
        }
        "login" => login(&caller),
        "status" => {
            print_status();
            Ok(0)
        }
        other => Err(format!("unknown command '{other}'")),
    }
}

fn emit(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

// ---------------------------------------------------------------------------
// Caller identity
// ---------------------------------------------------------------------------

struct Caller {
    uid: u32,
    gid: u32,
    name: String,
}

impl Caller {
    fn detect() -> Result<Caller, String> {
        // PKEXEC_UID is set by pkexec and cannot be forged by the caller
        // (pkexec clears the environment). SUDO_UID allows `sudo` for debugging.
        let raw = std::env::var("PKEXEC_UID")
            .or_else(|_| std::env::var("SUDO_UID"))
            .map_err(|_| "cannot determine the calling user (run through pkexec)".to_string())?;
        let uid: u32 = raw.trim().parse().map_err(|_| "invalid caller uid".to_string())?;
        if uid == 0 {
            return Err("the GUI must not run as root".into());
        }
        let (name, gid) = lookup_user(uid).ok_or_else(|| format!("unknown user id {uid}"))?;
        if !valid_username(&name) {
            return Err("unsupported user name".into());
        }
        Ok(Caller { uid, gid, name })
    }

    /// The CyberGhost CLI hardcodes the home directory to /home/<user>.
    fn cg_home(&self) -> PathBuf {
        PathBuf::from(format!("/home/{}/.cyberghost", self.name))
    }
}

fn lookup_user(uid: u32) -> Option<(String, u32)> {
    let mut buf = vec![0u8; 16384];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            uid as libc::uid_t,
            &mut pwd,
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            &mut result,
        )
    };
    if rc != 0 || result.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr(pwd.pw_name) }.to_string_lossy().into_owned();
    Some((name, pwd.pw_gid as u32))
}

fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-@".contains(c))
        && name != "."
        && name != ".."
}

// ---------------------------------------------------------------------------
// Argument validation
// ---------------------------------------------------------------------------

fn valid_country(v: &str) -> bool {
    v.len() == 2 && v.chars().all(|c| c.is_ascii_alphabetic())
}

fn valid_city(v: &str) -> bool {
    let len = v.chars().count();
    (1..=64).contains(&len)
        && !v.starts_with('-')
        && v.chars().all(|c| c.is_alphanumeric() || " .'`-()".contains(c))
}

fn valid_server(v: &str) -> bool {
    (2..=64).contains(&v.len())
        && v.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn valid_service(v: &str) -> bool {
    let len = v.chars().count();
    (1..=64).contains(&len)
        && !v.starts_with('-')
        && v.chars().all(|c| c.is_alphanumeric() || " +&.'`,()!:/_-".contains(c))
}

#[derive(Default)]
struct ConnectOptions {
    protocol: String,
    transport: Option<String>,
    server_type: String,
    service: Option<String>,
    country: String,
    city: Option<String>,
    server: Option<String>,
    killswitch: bool,
    allow_lan: bool,
}

fn parse_connect(args: &[String]) -> Result<ConnectOptions, String> {
    let mut o = ConnectOptions {
        protocol: "openvpn".into(),
        server_type: "traffic".into(),
        ..Default::default()
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = |name: &str| -> Result<String, String> {
            it.next().cloned().ok_or_else(|| format!("missing value for {name}"))
        };
        match flag.as_str() {
            "--protocol" => o.protocol = value(flag)?,
            "--transport" => o.transport = Some(value(flag)?),
            "--type" => o.server_type = value(flag)?,
            "--service" => o.service = Some(value(flag)?),
            "--country" => o.country = value(flag)?,
            "--city" => o.city = Some(value(flag)?),
            "--server" => o.server = Some(value(flag)?),
            "--killswitch" => o.killswitch = true,
            "--allow-lan" => o.allow_lan = true,
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if !matches!(o.protocol.as_str(), "openvpn" | "wireguard") {
        return Err("invalid protocol".into());
    }
    if let Some(t) = &o.transport {
        if !matches!(t.as_str(), "udp" | "tcp") {
            return Err("invalid transport".into());
        }
    }
    if !matches!(o.server_type.as_str(), "traffic" | "streaming" | "torrent") {
        return Err("invalid server type".into());
    }
    if !valid_country(&o.country) {
        return Err("invalid or missing country code".into());
    }
    if let Some(c) = &o.city {
        if !valid_city(c) {
            return Err("invalid city name".into());
        }
    }
    if let Some(s) = &o.server {
        if !valid_server(s) {
            return Err("invalid server name".into());
        }
        if o.city.is_none() {
            return Err("a server requires a city".into());
        }
    }
    match (&o.server_type[..], &o.service) {
        ("streaming", Some(s)) if valid_service(s) => {}
        ("streaming", _) => return Err("invalid or missing streaming service".into()),
        (_, Some(_)) => return Err("a streaming service requires --type streaming".into()),
        _ => {}
    }
    Ok(o)
}

// ---------------------------------------------------------------------------
// Running the CLI inside a pseudo terminal
// ---------------------------------------------------------------------------

/// Runs the CyberGhost CLI as root for `caller`.
///
/// The CLI is a PyInstaller binary: on a pipe its stdout is block buffered, so
/// progress messages would only arrive when it exits. Running it on a pty makes
/// Python line-buffer its output, which lets the GUI show live progress.
fn run_cli(
    caller: &Caller,
    args: &[String],
    stdin_data: Option<&str>,
    extra_env: &[(&str, &str)],
    on_line: impl FnMut(&str),
) -> Result<i32, String> {
    verify_cli()?;
    let uid = caller.uid.to_string();
    let gid = caller.gid.to_string();
    let mut env: Vec<(&str, &str)> = vec![
        ("HOME", "/root"),
        ("USER", &caller.name),
        ("LOGNAME", &caller.name),
        ("SUDO_USER", &caller.name),
        ("SUDO_UID", &uid),
        ("SUDO_GID", &gid),
    ];
    env.extend_from_slice(extra_env);
    run_on_pty(CLI_PATH, args, stdin_data, &env, on_line)
}

fn run_on_pty(
    program: &str,
    args: &[String],
    stdin_data: Option<&str>,
    env: &[(&str, &str)],
    mut on_line: impl FnMut(&str),
) -> Result<i32, String> {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    let mut ws = libc::winsize { ws_row: 50, ws_col: 250, ws_xpixel: 0, ws_ypixel: 0 };
    let rc = unsafe {
        libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &mut ws)
    };
    if rc != 0 {
        return Err(format!("openpty failed: {}", io::Error::last_os_error()));
    }
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    unsafe {
        libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
    }

    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_clear()
        .env("PATH", SAFE_PATH)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TERM", "dumb")
        .current_dir("/");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out_fd = slave.try_clone().map_err(|e| e.to_string())?;
    let err_fd = slave.try_clone().map_err(|e| e.to_string())?;
    cmd.stdout(Stdio::from(out_fd)).stderr(Stdio::from(err_fd));
    cmd.stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() });
    unsafe {
        cmd.pre_exec(|| {
            // Detach from any controlling terminal of the caller.
            libc::setsid();
            Ok(())
        });
    }

    let mut child = cmd.spawn().map_err(|e| format!("cannot start {program}: {e}"))?;
    drop(slave);
    drop(cmd);

    if let (Some(data), Some(mut stdin)) = (stdin_data, child.stdin.take()) {
        let _ = stdin.write_all(data.as_bytes());
        // dropping stdin closes the pipe so further prompts get EOF
    }

    let mut reader = unsafe { File::from_raw_fd(libc::dup(master.as_raw_fd())) };
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut exited_at: Option<Instant> = None;
    let mut status_code: Option<i32> = None;

    loop {
        let mut pfd = libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ready = unsafe { libc::poll(&mut pfd, 1, 200) };
        if ready > 0 && (pfd.revents & libc::POLLIN) != 0 {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=pos).collect();
                        let text = String::from_utf8_lossy(&line);
                        on_line(text.trim_end_matches(['\n', '\r']).trim_end_matches('\r'));
                    }
                }
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        } else if ready > 0 && (pfd.revents & (libc::POLLHUP | libc::POLLERR)) != 0 {
            break;
        }

        if status_code.is_none() {
            if let Ok(Some(st)) = child.try_wait() {
                status_code = Some(st.code().unwrap_or(1));
                exited_at = Some(Instant::now());
            }
        }
        // A daemonised child (openvpn) could keep the pty open; once the CLI
        // itself is gone, drain briefly and stop.
        if let Some(t) = exited_at {
            if t.elapsed() > Duration::from_millis(700) {
                break;
            }
        }
    }
    if !pending.is_empty() {
        let text = String::from_utf8_lossy(&pending).to_string();
        let text = text.trim_end_matches(['\n', '\r']);
        if !text.trim().is_empty() {
            on_line(text);
        }
    }
    let code = match status_code {
        Some(c) => c,
        None => child.wait().map(|s| s.code().unwrap_or(1)).unwrap_or(1),
    };
    Ok(code)
}

/// Refuse to execute a CLI binary that an unprivileged user could have replaced.
fn verify_cli() -> Result<(), String> {
    let real = fs::canonicalize(CLI_PATH)
        .map_err(|_| format!("the CyberGhost CLI is not installed ({CLI_PATH})"))?;
    for path in [real.as_path(), Path::new("/usr/local/cyberghost")] {
        let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(format!("refusing to run {}: it must be owned by root and not writable by others", path.display()));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// VPN state detection
// ---------------------------------------------------------------------------

fn openvpn_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
            if let Ok(comm) = fs::read_to_string(format!("/proc/{pid}/comm")) {
                if comm.trim() == "openvpn" {
                    pids.push(pid);
                }
            }
        }
    }
    pids
}

fn wireguard_up() -> bool {
    Path::new(&format!("/sys/class/net/{WG_IFACE}")).exists()
}

/// OpenVPN interfaces: classic tun devices (`tun_flags` in sysfs) and kernel
/// data-channel-offload devices (DEVTYPE=ovpn), which have no `tun_flags`.
fn is_openvpn_iface(dir: &Path, name: &str) -> bool {
    if name == WG_IFACE {
        return false;
    }
    let numbered_tun = name.strip_prefix("tun").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    dir.join("tun_flags").exists()
        || numbered_tun
        || fs::read_to_string(dir.join("uevent")).map(|u| u.lines().any(|l| l == "DEVTYPE=ovpn")).unwrap_or(false)
}

fn tun_interfaces() -> Vec<String> {
    let mut list = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/net") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if is_openvpn_iface(&e.path(), &name) {
                list.push(name);
            }
        }
    }
    list.sort();
    list
}

fn other_wireguard_up() -> bool {
    fs::read_dir("/sys/class/net")
        .map(|rd| {
            rd.flatten().any(|e| {
                e.file_name() != WG_IFACE
                    && fs::read_to_string(e.path().join("uevent")).map(|u| u.contains("DEVTYPE=wireguard")).unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn vpn_up() -> bool {
    wireguard_up() || !openvpn_pids().is_empty()
}

fn print_status() {
    let ks = Path::new(KS_MARKER).exists();
    if wireguard_up() {
        emit(&format!("@@STATUS up wireguard {WG_IFACE} killswitch={}", if ks { "on" } else { "off" }));
    } else if !openvpn_pids().is_empty() {
        let iface = tun_interfaces().into_iter().next().unwrap_or_else(|| "tun0".into());
        emit(&format!("@@STATUS up openvpn {iface} killswitch={}", if ks { "on" } else { "off" }));
    } else {
        emit(&format!("@@STATUS down - - killswitch={}", if ks { "on" } else { "off" }));
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn connect(caller: &Caller, args: &[String]) -> Result<i32, String> {
    let o = parse_connect(args)?;

    // The CLI needs to reach the CyberGhost API and the new server.
    if Path::new(KS_MARKER).exists() {
        killswitch_remove();
        emit("@@KILLSWITCH off");
    }

    if vpn_up() {
        emit("@@STEP Closing the current connection");
        run_cli(caller, &["--stop".into()], None, &[], |l| emit(l))?;
    }
    cleanup_leftovers();

    let mut cli_args: Vec<String> = vec![format!("--{}", o.protocol)];
    // The CLI switches to its TCP configuration whenever --connection is
    // present (even "--connection udp"), so only pass it for TCP.
    if o.protocol == "openvpn" && o.transport.as_deref() == Some("tcp") {
        cli_args.push("--connection".into());
        cli_args.push("tcp".into());
    }
    match o.server_type.as_str() {
        "torrent" => cli_args.push("--torrent".into()),
        "streaming" => {
            cli_args.push("--streaming".into());
            cli_args.push(o.service.clone().unwrap_or_default());
        }
        _ => {}
    }
    cli_args.push("--country-code".into());
    cli_args.push(o.country.to_lowercase());
    if let Some(c) = &o.city {
        cli_args.push("--city".into());
        cli_args.push(c.to_lowercase());
    }
    if let Some(s) = &o.server {
        cli_args.push("--server".into());
        cli_args.push(s.to_lowercase());
    }
    cli_args.push("--connect".into());

    emit("@@STEP Preparing connection");
    let mut transcript: Vec<String> = Vec::new();
    let code = run_cli(caller, &cli_args, None, &[], |line| {
        emit(line);
        if let Some(rest) = line.split("Select server ...").nth(1) {
            let name = rest.trim();
            if !name.is_empty() && valid_server(name) {
                emit(&format!("@@SERVER {name}"));
            }
            emit("@@STEP Connecting");
        } else if line.starts_with("Connecting") {
            emit("@@STEP Connecting");
        } else if valid_server(line.trim()) && line.trim().contains("-s") {
            emit(&format!("@@SERVER {}", line.trim()));
        }
        transcript.push(line.to_string());
    })?;

    // Give the interface a moment to appear.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut iface = None;
    while Instant::now() < deadline {
        iface = current_iface(&o.protocol);
        if iface.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let established = transcript.iter().any(|l| l.contains("connection established"));
    match iface {
        Some(iface) if established || code == 0 => {
            if o.killswitch {
                match killswitch_apply(caller, &o.protocol, o.allow_lan) {
                    Ok(endpoint) => emit(&format!("@@KILLSWITCH on {endpoint}")),
                    Err(e) => emit(&format!("@@WARN Kill switch could not be enabled: {e}")),
                }
            }
            emit(&format!("@@RESULT ok {} {}", o.protocol, iface));
            Ok(0)
        }
        _ => {
            cleanup_leftovers();
            let msg = failure_message(&transcript);
            emit(&format!("@@RESULT fail {msg}"));
            Ok(1)
        }
    }
}

fn current_iface(protocol: &str) -> Option<String> {
    if protocol == "wireguard" {
        wireguard_up().then(|| WG_IFACE.to_string())
    } else if !openvpn_pids().is_empty() {
        tun_interfaces().into_iter().next()
    } else {
        None
    }
}

fn failure_message(transcript: &[String]) -> String {
    let keywords = ["error", "failed", "cannot", "can't", "could not", "not found", "does not", "invalid", "plan", "expired", "unavailable", "stopped"];
    transcript
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| {
            let low = l.to_lowercase();
            !l.is_empty() && keywords.iter().any(|k| low.contains(k))
        })
        .map(|l| l.chars().take(300).collect())
        .unwrap_or_else(|| "The VPN connection could not be established.".to_string())
}

/// Removes tunnels the CLI may leave behind after a failed attempt.
fn cleanup_leftovers() {
    if wireguard_up() {
        let _ = Command::new("wg-quick")
            .args(["down", WG_IFACE])
            .env_clear()
            .env("PATH", SAFE_PATH)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    repair_network();
}

/// A resolv.conf written by the CLI only holds "nameserver" lines (no
/// comments, no search domains); system tools always add a header.
fn looks_like_cli_resolv_conf(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    !lines.is_empty() && lines.iter().all(|l| l.starts_with("nameserver "))
}

/// Undoes what an abruptly lost tunnel leaves behind (the CLI's down hooks did
/// not run): DNS pointing at the VPN resolver and wg-quick policy rules.
fn repair_network() {
    let wg = wireguard_up();
    let ovpn = !openvpn_pids().is_empty();
    let resolv = Path::new("/etc/resolv.conf");

    if !wg {
        // wg-quick PostDown without systemd-resolved
        let backup = Path::new("/etc/resolv.conf.wgcg");
        if let Ok(saved) = fs::read(backup) {
            let current = fs::read_to_string(resolv).unwrap_or_default();
            if looks_like_cli_resolv_conf(&current) {
                let _ = fs::write(resolv, saved);
            }
            let _ = fs::remove_file(backup);
        }
        // wg-quick uses table/fwmark 51820 for every tunnel: leave the rules
        // alone when another WireGuard interface is up.
        for family in if other_wireguard_up() { [].as_slice() } else { ["-4", "-6"].as_slice() } {
            for rule in [&["rule", "delete", "table", "51820"][..], &["rule", "delete", "table", "main", "suppress_prefixlength", "0"][..]] {
                for _ in 0..8 {
                    let ok = Command::new("ip")
                        .arg(family)
                        .args(rule)
                        .env_clear()
                        .env("PATH", SAFE_PATH)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !ok {
                        break;
                    }
                }
            }
        }
    }
    if !ovpn {
        // update-systemd-resolved "down" without systemd-resolved
        let backup = Path::new("/etc/resolv.conf.cyberghost");
        let current = fs::read_to_string(resolv).unwrap_or_default();
        if backup.exists() && !wg && looks_like_cli_resolv_conf(&current) {
            if let Ok(saved) = fs::read(backup) {
                if fs::symlink_metadata(backup).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                    let _ = fs::remove_file(resolv);
                    let _ = fs::rename(backup, resolv);
                } else {
                    let _ = fs::write(resolv, saved);
                }
            }
        }
    }
}

fn disconnect(caller: &Caller) -> Result<i32, String> {
    emit("@@STEP Disconnecting");
    let had_ks = Path::new(KS_MARKER).exists();
    run_cli(caller, &["--stop".into()], None, &[], |l| emit(l))?;
    cleanup_leftovers();
    for pid in openvpn_pids() {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    if had_ks {
        killswitch_remove();
        emit("@@KILLSWITCH off");
    }
    if vpn_up() {
        std::thread::sleep(Duration::from_millis(800));
    }
    if vpn_up() {
        emit("@@RESULT fail A VPN tunnel is still active.");
        return Ok(1);
    }
    repair_network();
    emit("@@RESULT ok");
    Ok(0)
}

// ---------------------------------------------------------------------------
// Kill switch (nftables)
// ---------------------------------------------------------------------------

fn nft_binary() -> Option<&'static str> {
    ["/usr/sbin/nft", "/usr/bin/nft", "/sbin/nft"].into_iter().find(|p| Path::new(p).exists())
}

fn killswitch_apply(caller: &Caller, protocol: &str, allow_lan: bool) -> Result<String, String> {
    let nft = nft_binary().ok_or("nftables (nft) is not installed")?;
    let endpoints = vpn_endpoints(caller, protocol);
    if endpoints.is_empty() {
        return Err("the VPN server address could not be determined".into());
    }

    let rules = killswitch_rules(&endpoints, allow_lan);

    let mut child = Command::new(nft)
        .args(["-f", "-"])
        .env_clear()
        .env("PATH", SAFE_PATH)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run nft: {e}"))?;
    child.stdin.take().unwrap().write_all(rules.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let _ = fs::create_dir_all(RUN_DIR);
    let _ = fs::set_permissions(RUN_DIR, fs::Permissions::from_mode(0o755));
    let joined = endpoints.join(",");
    fs::write(KS_MARKER, format!("{protocol} {joined}\n")).map_err(|e| e.to_string())?;
    let _ = fs::set_permissions(KS_MARKER, fs::Permissions::from_mode(0o644));
    Ok(joined)
}

/// nftables ruleset: drop all outgoing traffic except loopback, the tunnel
/// interfaces, the VPN server itself, DHCP/NDP and (optionally) the LAN.
fn killswitch_rules(endpoints: &[String], allow_lan: bool) -> String {
    let mut rules = String::new();
    rules.push_str(&format!("table inet {KS_TABLE}\ndelete table inet {KS_TABLE}\n"));
    rules.push_str(&format!("table inet {KS_TABLE} {{\n  chain output {{\n    type filter hook output priority -10; policy drop;\n"));
    rules.push_str("    oifname \"lo\" accept\n");
    rules.push_str("    oifname \"tun*\" accept\n");
    rules.push_str(&format!("    oifname \"{WG_IFACE}\" accept\n"));
    for ep in endpoints {
        if ep.contains(':') {
            rules.push_str(&format!("    ip6 daddr {ep} accept\n"));
        } else {
            rules.push_str(&format!("    ip daddr {ep} accept\n"));
        }
    }
    rules.push_str("    udp sport 68 udp dport 67 accept\n");
    rules.push_str("    icmpv6 type { nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert } accept\n");
    if allow_lan {
        rules.push_str("    ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255 } accept\n");
        rules.push_str("    ip6 daddr { fe80::/10, fc00::/7, ff00::/8 } accept\n");
    }
    rules.push_str("  }\n}\n");
    rules
}

fn killswitch_remove() {
    if let Some(nft) = nft_binary() {
        let _ = Command::new(nft)
            .args(["delete", "table", "inet", KS_TABLE])
            .env_clear()
            .env("PATH", SAFE_PATH)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = fs::remove_file(KS_MARKER);
}

fn is_ip(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
}

/// Peer addresses from an OpenVPN log, newest first
/// ("UDPv4 link remote: [AF_INET]203.0.113.5:443").
fn endpoints_from_openvpn_log(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines().rev() {
        if !(line.contains("link remote:") || line.contains("Peer Connection Initiated") || line.contains("TCP connection established")) {
            continue;
        }
        if let Some(idx) = line.find("[AF_INET6]").or_else(|| line.find("[AF_INET]")) {
            let rest = &line[idx..];
            let addr = rest.split(']').nth(1).unwrap_or("");
            let host = if rest.starts_with("[AF_INET6]") {
                addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr)
            } else {
                addr.split(':').next().unwrap_or("")
            };
            let host = host.trim();
            if is_ip(host) && !found.iter().any(|f| f == host) {
                found.push(host.to_string());
            }
            if found.len() >= 2 {
                break;
            }
        }
    }
    found
}

/// Addresses of the VPN server the tunnel talks to (these must stay reachable).
fn vpn_endpoints(caller: &Caller, protocol: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if protocol == "wireguard" {
        if let Ok(out) = Command::new("wg")
            .args(["show", WG_IFACE, "endpoints"])
            .env_clear()
            .env("PATH", SAFE_PATH)
            .output()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some(ep) = line.split_whitespace().nth(1) {
                    let host = if let Some(rest) = ep.strip_prefix('[') {
                        rest.split(']').next().unwrap_or("")
                    } else {
                        ep.rsplit_once(':').map(|(h, _)| h).unwrap_or(ep)
                    };
                    if is_ip(host) {
                        found.push(host.to_string());
                    }
                }
            }
        }
    } else {
        // The OpenVPN log of the connection names the peer address.
        let dir = PathBuf::from(LOG_ROOT).join(&caller.name);
        let newest = fs::read_dir(&dir).ok().and_then(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".log"))
                .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        });
        if let Some(entry) = newest {
            if let Ok(text) = fs::read_to_string(entry.path()) {
                found = endpoints_from_openvpn_log(&text);
            }
        }
    }
    found
}

// ---------------------------------------------------------------------------
// Account setup
// ---------------------------------------------------------------------------

/// Runs `f` with the effective uid/gid of the caller, so file operations inside
/// the user's home directory cannot be redirected by symlinks to root files.
fn as_user<T>(caller: &Caller, f: impl FnOnce() -> T) -> T {
    unsafe {
        libc::setegid(caller.gid as libc::gid_t);
        libc::seteuid(caller.uid as libc::uid_t);
    }
    let out = f();
    unsafe {
        libc::seteuid(0);
        libc::setegid(0);
    }
    out
}

fn read_user_file(caller: &Caller, path: &Path) -> Option<Vec<u8>> {
    as_user(caller, || {
        let mut f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).ok()?;
        let mut data = Vec::new();
        f.read_to_end(&mut data).ok()?;
        Some(data)
    })
}

fn write_user_file(caller: &Caller, path: &Path, data: &[u8]) -> io::Result<()> {
    as_user(caller, || {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        f.write_all(data)
    })
}

fn blank_password(config: &str) -> String {
    let mut out = String::new();
    let mut in_account = false;
    for line in config.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_account = t.eq_ignore_ascii_case("[account]");
        }
        if in_account && t.split('=').next().map(str::trim) == Some("password") {
            out.push_str("password = \n");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn login(caller: &Caller) -> Result<i32, String> {
    let mut input = String::new();
    io::stdin().take(4096).read_to_string(&mut input).map_err(|e| e.to_string())?;
    let mut lines = input.split('\n').map(|l| l.trim_end_matches('\r'));
    let username = lines.next().unwrap_or("").trim().to_string();
    let password = lines.next().unwrap_or("").to_string();
    if username.is_empty() || username.len() > 128 || username.chars().any(char::is_control) {
        return Err("invalid username".into());
    }
    if password.is_empty() || password.len() > 256 || password.contains('\0') {
        return Err("invalid password".into());
    }

    let user_home = PathBuf::from(format!("/home/{}", caller.name));
    if !user_home.is_dir() {
        return Err(format!(
            "the CyberGhost CLI requires the home directory /home/{} (it is hardcoded in the CLI)",
            caller.name
        ));
    }
    let cg_home = caller.cg_home();
    let config_path = cg_home.join("config.ini");
    let backup = read_user_file(caller, &config_path);

    // Answers for the interactive prompts of `--setup` when a configuration
    // already exists: override it, change the credentials, keep the device.
    let answers = match &backup {
        Some(data) => {
            let text = String::from_utf8_lossy(data).to_lowercase();
            let mut a = String::from("y\n");
            if text.contains("[account]") {
                a.push_str("y\n");
            }
            a.push_str("n\n");
            a
        }
        None => String::new(),
    };

    emit("@@STEP Registering this device");
    let env = [("CG_USERNAME", username.as_str()), ("CG_PASSWORD", password.as_str())];
    let mut transcript = Vec::new();
    let code = run_cli(caller, &["--setup".into()], Some(&answers), &env, |l| {
        if !l.contains("[ENTER]") {
            emit(l);
        }
        transcript.push(l.to_string());
    })?;

    emit("@@STEP Verifying your account");
    let mut verify = Vec::new();
    let vcode = run_cli(caller, &["--traffic".into(), "--country-code".into()], None, &[], |l| {
        verify.push(l.to_string())
    })?;
    let verified = vcode == 0 && verify.iter().any(|l| l.contains("Country Code"));

    if verified && code == 0 {
        emit("@@RESULT ok");
        return Ok(0);
    }

    // Roll back so a wrong password does not stay in the configuration.
    match &backup {
        Some(data) => {
            let _ = write_user_file(caller, &config_path, data);
        }
        None => {
            if let Some(data) = read_user_file(caller, &config_path) {
                let text = blank_password(&String::from_utf8_lossy(&data));
                let _ = write_user_file(caller, &config_path, text.as_bytes());
            }
        }
    }
    let _ = as_user(caller, || fs::remove_file(cg_home.join("token")));

    let all: Vec<String> = transcript.into_iter().chain(verify).collect();
    let low: Vec<String> = all.iter().map(|l| l.to_lowercase()).collect();
    let msg = if low.iter().any(|l| l.contains("wrong login credentials") || l.contains("authentication error")) {
        "Invalid username or password!".to_string()
    } else {
        failure_message(&all)
    };
    emit(&format!("@@RESULT fail {msg}"));
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn pty_relays_lines_live() {
        let start = Instant::now();
        let mut seen: Vec<(String, u128)> = Vec::new();
        let code = run_on_pty(
            "/bin/sh",
            &s(&["-c", "printf 'Select server ... '; sleep 0.4; echo paris-s1-i01; read a; echo got:$a; exit 3"]),
            Some("y\n"),
            &[],
            |l| seen.push((l.to_string(), start.elapsed().as_millis())),
        )
        .unwrap();
        assert_eq!(code, 3);
        assert_eq!(seen[0].0, "Select server ... paris-s1-i01");
        assert_eq!(seen[1].0, "got:y");
    }

    #[test]
    fn parses_openvpn_peer() {
        let log = "2026-12-30 01:49:33 us=66655 UDPv4 link remote: [AF_INET]198.51.100.23:443\n\
                   2026-12-30 01:49:33 us=82377 TLS: Initial packet from [AF_INET]198.51.100.23:443, sid=b5b68ec9\n\
                   2026-12-30 01:49:33 us=186349 [paris-rack463.nodes.gen4.ninja] Peer Connection Initiated with [AF_INET]198.51.100.23:443\n";
        assert_eq!(endpoints_from_openvpn_log(log), vec!["198.51.100.23".to_string()]);
        assert!(endpoints_from_openvpn_log("nothing here").is_empty());
    }

    #[test]
    fn recognises_cli_resolv_conf() {
        assert!(looks_like_cli_resolv_conf("nameserver 10.101.0.243\n"));
        assert!(!looks_like_cli_resolv_conf("# Generated by NetworkManager\nnameserver 192.168.1.1\n"));
        assert!(!looks_like_cli_resolv_conf(""));
    }

    #[test]
    fn renders_killswitch_rules() {
        let rules = killswitch_rules(&["198.51.100.7".into(), "2001:db8::1".into()], true);
        assert!(rules.contains("policy drop"));
        assert!(rules.contains("ip daddr 198.51.100.7 accept"));
        assert!(rules.contains("ip6 daddr 2001:db8::1 accept"));
        assert!(rules.contains("192.168.0.0/16"));
        assert!(!killswitch_rules(&["198.51.100.7".into()], false).contains("192.168.0.0/16"));
        // written out so it can be checked with `nft -c -f` in a test container
        let _ = fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/target/killswitch-test.nft"), rules);
    }

    #[test]
    fn validates_connect_arguments() {
        let ok = parse_connect(&s(&["--protocol", "wireguard", "--country", "FR", "--city", "Paris", "--server", "paris-s404-i01"]));
        assert!(ok.is_ok());
        assert!(parse_connect(&s(&["--country", "FRA"])).is_err());
        assert!(parse_connect(&s(&["--country", "FR", "--city", "--evil"])).is_err());
        assert!(parse_connect(&s(&["--country", "FR", "--server", "x-s1"])).is_err());
        assert!(parse_connect(&s(&["--country", "US", "--type", "streaming", "--service", "Netflix US"])).is_ok());
        assert!(parse_connect(&s(&["--country", "US", "--type", "streaming"])).is_err());
        assert!(parse_connect(&s(&["--country", "US", "--service", "Netflix US"])).is_err());
        assert!(parse_connect(&s(&["--country", "US", "--city", "New York; rm"])).is_err());
        assert!(parse_connect(&s(&["--country", "FR", "--protocol", "ikev2"])).is_err());
        assert!(valid_city("Saint-Étienne"));
        assert!(valid_city("Singapore-2"));
        assert!(valid_service("L`Equipe FR"));
        assert!(!valid_city("Paris\nx"));
        assert!(!valid_service("--connect"));
        assert!(valid_service("Disney Plus US"));
        assert!(valid_service("HBO Max CH"));
    }

    #[test]
    fn blanks_password_only_in_account_section() {
        let cfg = "[account]\nusername = a\npassword = secret\n\n[device]\nname = x\npassword = keep\n";
        let out = blank_password(cfg);
        assert!(out.contains("password = \n"));
        assert!(!out.contains("secret"));
        assert!(out.contains("password = keep"));
    }

    #[test]
    fn failure_message_picks_error_line() {
        let t = s(&["Prepare OpenVPN connection ...", "An error occured! The OpenVPN connection failed!", "See log"]);
        assert_eq!(failure_message(&t), "An error occured! The OpenVPN connection failed!");
    }
}
