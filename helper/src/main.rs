//! Privileged helper for the CyberGhost VPN Linux GUI.
//!
//! The GUI runs unprivileged. Every operation that needs root (connecting,
//! disconnecting, account setup, kill switch) goes through this binary, which is
//! started with `pkexec` and authorised by the polkit policy
//! `org.cgvpn.gui.helper`.
//!
//! The helper only ever executes the CyberGhost CLI installed at
//! `/usr/local/cyberghost/cyberghostvpn` (root owned) with a fixed, validated set
//! of arguments, plus `nft`, `ip`, `wg` and `wg-quick` from the system
//! directories. Output is relayed line by line on stdout; lines starting with
//! `@@` are machine readable status lines for the GUI, every other line is CLI
//! output (a CLI line starting with `@@` is relayed with a leading space).

use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const CLI_PATH: &str = "/usr/local/cyberghost/cyberghostvpn";
const RESOLVED_HOOK: &str = "/usr/local/cyberghost/update-systemd-resolved";
const OPENVPN_CD: &str = "/usr/local/cyberghost/openvpn";
const RUN_DIR: &str = "/run/cyberghost-vpn-gui";
const KS_MARKER: &str = "/run/cyberghost-vpn-gui/killswitch";
const TUNNEL_FILE: &str = "/run/cyberghost-vpn-gui/tunnel";
const IPV6_SAVED: &str = "/run/cyberghost-vpn-gui/ipv6-saved";
const LOCK_FILE: &str = "/run/cyberghost-vpn-gui/lock";
const CONNECT_PID: &str = "/run/cyberghost-vpn-gui/connect.pid";
const KS_TABLE: &str = "cgvpn_killswitch";
const V6_TABLE: &str = "cgvpn_v6guard";
const WG_IFACE: &str = "cyberghost";
const WG_DEFAULT_TABLE: u32 = 51820;
const SAFE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const SYSTEM_BIN_DIRS: [&str; 4] = ["/usr/sbin", "/usr/bin", "/sbin", "/bin"];
const LOG_ROOT: &str = "/var/log/cyberghost";
const RESOLVER_USERS: [&str; 2] = ["systemd-resolve", "dnsmasq"];

const CONNECT_TIMEOUT: Duration = Duration::from_secs(150);
const STOP_TIMEOUT: Duration = Duration::from_secs(60);
const SETUP_TIMEOUT: Duration = Duration::from_secs(120);
const VERIFY_TIMEOUT: Duration = Duration::from_secs(60);
const LOCK_WAIT: Duration = Duration::from_secs(20);
const CANCEL_WAIT: Duration = Duration::from_secs(15);
const MAX_LINE: usize = 64 * 1024;
const MAX_TRANSCRIPT: usize = 300;
const LOG_TAIL: u64 = 256 * 1024;
const MAX_CONFIG: u64 = 64 * 1024;

const CANCELLED_MSG: &str = "The connection was cancelled.";
const TIMEOUT_MSG: &str = "The CyberGhost CLI did not respond in time.";

const PRIVATE4: &str = "10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255";
const PRIVATE6: &str = "fc00::/7, fe80::/10, ff00::/8";
const ICMPV6_LOCAL: &str = "icmpv6 type { nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert, mld2-listener-report }";
const DNS_PORTS: &str = "meta l4proto { tcp, udp } th dport { 53, 853 }";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(msg) => {
            emit(&format!("@@RESULT fail {}", clean_line(&msg)));
            1
        }
    };
    let _ = io::stdout().flush();
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<i32, String> {
    let command = args.first().map_or("help", String::as_str);
    match command {
        "version" | "--version" => {
            emit(&format!("@@VERSION {VERSION}"));
            return Ok(0);
        }
        "help" | "--help" => {
            print_help();
            return Ok(0);
        }
        "status" => {
            print_status();
            return Ok(0);
        }
        "connect" | "disconnect" | "killswitch-off" | "cleanup" | "login" => {}
        other => return Err(format!("unknown command '{other}'")),
    }

    if unsafe { libc::geteuid() } != 0 {
        return Err("the helper must run as root (it is started through pkexec)".into());
    }
    // Root's supplementary groups must not leak into the CLI or into the
    // file operations done as the calling user.
    if unsafe { libc::setgroups(0, std::ptr::null()) } != 0 {
        return Err(format!("cannot drop supplementary groups: {}", io::Error::last_os_error()));
    }
    // Never let a caller-controlled umask weaken the files the CLI creates.
    unsafe { libc::umask(0o022) };

    let caller = Caller::detect()?;

    match command {
        "connect" => connect(&caller, &args[1..]),
        "disconnect" => disconnect(&caller),
        "killswitch-off" => killswitch_off(),
        "cleanup" => cleanup(),
        _ => login(&caller),
    }
}

fn print_help() {
    println!(
        "cyberghost-vpn-helper {VERSION}\n\nUsage (through pkexec):\n  \
         connect --protocol openvpn|wireguard [--transport udp|tcp] [--type traffic|streaming|torrent]\n          \
         [--service NAME] --country CC [--city NAME] [--server NAME] [--killswitch] [--allow-lan]\n  \
         disconnect       (also cancels a connect that is still running)\n  \
         killswitch-off\n  \
         cleanup          (repairs DNS, routing rules and IPv6 when no tunnel is up)\n  \
         login            (username and password on stdin, one per line)\n  \
         status           (no root needed)\n  \
         version\n\n\
         Run directly by root (package scripts), disconnect, killswitch-off, cleanup and status\n\
         work without a calling user."
    );
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

fn emit(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Removes control characters (tab is kept).
fn clean_line(line: &str) -> String {
    line.chars().filter(|c| *c == '\t' || !c.is_control()).collect()
}

/// A relayed CLI line can never be mistaken for a status line.
fn relay_line(line: &str) -> String {
    let clean = clean_line(line);
    if clean.starts_with("@@") {
        format!(" {clean}")
    } else {
        clean
    }
}

fn relay(line: &str) {
    emit(&relay_line(line));
}

fn warn(text: &str) {
    emit(&format!("@@WARN {}", clean_line(text)));
}

fn push_capped(transcript: &mut Vec<String>, line: &str) {
    if transcript.len() >= MAX_TRANSCRIPT {
        transcript.remove(0);
    }
    transcript.push(line.to_string());
}

// ---------------------------------------------------------------------------
// Caller identity
// ---------------------------------------------------------------------------

struct Caller {
    uid: u32,
    gid: u32,
    name: String,
    /// Run directly by root (package scripts): no user configuration is used.
    maintenance: bool,
}

impl Caller {
    fn detect() -> Result<Caller, String> {
        // PKEXEC_UID is set by pkexec and cannot be forged by the caller
        // (pkexec clears the environment). SUDO_UID allows `sudo` for debugging.
        let raw = std::env::var("PKEXEC_UID").or_else(|_| std::env::var("SUDO_UID")).ok();
        let uid: u32 = match raw {
            Some(raw) => raw.trim().parse().map_err(|_| "invalid caller uid".to_string())?,
            None if unsafe { libc::getuid() } == 0 => 0,
            None => return Err("cannot determine the calling user (run through pkexec)".into()),
        };
        if uid == 0 {
            return Ok(Caller::root());
        }
        let (name, gid) = lookup_user(uid).ok_or_else(|| format!("unknown user id {uid}"))?;
        if !valid_username(&name) {
            return Err("unsupported user name".into());
        }
        Ok(Caller { uid, gid, name, maintenance: false })
    }

    /// Root pseudo-caller: the CLI runs with USER=root and no SUDO_* variables.
    fn root() -> Caller {
        Caller { uid: 0, gid: 0, name: "root".into(), maintenance: true }
    }

    fn require_user(&self) -> Result<(), String> {
        if self.maintenance {
            Err("the GUI must not run as root".into())
        } else {
            Ok(())
        }
    }

    /// The CyberGhost CLI hardcodes the home directory to /home/<user>.
    fn home(&self) -> String {
        format!("/home/{}", self.name)
    }
}

fn lookup_user(uid: u32) -> Option<(String, u32)> {
    let mut buf = vec![0u8; 16384];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe { libc::getpwuid_r(uid, &raw mut pwd, buf.as_mut_ptr().cast(), buf.len(), &raw mut result) };
    if rc != 0 || result.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr(pwd.pw_name) }.to_string_lossy().into_owned();
    Some((name, pwd.pw_gid))
}

fn lookup_uid(name: &str) -> Option<u32> {
    let cname = CString::new(name).ok()?;
    let mut buf = vec![0u8; 16384];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe { libc::getpwnam_r(cname.as_ptr(), &raw mut pwd, buf.as_mut_ptr().cast(), buf.len(), &raw mut result) };
    (rc == 0 && !result.is_null()).then_some(pwd.pw_uid)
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

/// Interface names end up inside nft rules: only plain names are accepted.
fn valid_iface(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name != "."
        && name != ".."
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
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
// Locking and cancellation
// ---------------------------------------------------------------------------

static CANCEL: AtomicBool = AtomicBool::new(false);

extern "C" fn on_cancel_signal(_: libc::c_int) {
    CANCEL.store(true, Ordering::SeqCst);
}

fn install_cancel_handler() {
    let handler = on_cancel_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    unsafe {
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
}

fn cancelled() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

fn ensure_run_dir() -> Result<(), String> {
    if let Err(e) = fs::create_dir(RUN_DIR) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(format!("{RUN_DIR}: {e}"));
        }
    }
    let meta = fs::symlink_metadata(RUN_DIR).map_err(|e| format!("{RUN_DIR}: {e}"))?;
    if !meta.is_dir() || meta.uid() != 0 {
        return Err(format!("{RUN_DIR} is not a directory owned by root"));
    }
    if meta.mode() & 0o7777 != 0o755 {
        fs::set_permissions(RUN_DIR, fs::Permissions::from_mode(0o755)).map_err(|e| format!("{RUN_DIR}: {e}"))?;
    }
    Ok(())
}

fn write_run_file(path: &str, content: &str) -> Result<(), String> {
    ensure_run_dir()?;
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))?;
    f.set_permissions(fs::Permissions::from_mode(0o644)).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(content.as_bytes()).map_err(|e| format!("{path}: {e}"))
}

/// Serialises the commands that change the VPN or firewall state.
fn acquire_lock() -> Result<File, String> {
    ensure_run_dir()?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(LOCK_FILE)
        .map_err(|e| format!("{LOCK_FILE}: {e}"))?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(file);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EWOULDBLOCK) && err.kind() != io::ErrorKind::Interrupted {
            return Err(format!("cannot lock {LOCK_FILE}: {err}"));
        }
        if cancelled() {
            return Err(CANCELLED_MSG.into());
        }
        if Instant::now() >= deadline {
            return Err("Another VPN operation is still running. Try again in a moment.".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Records the pid of a running connect so `disconnect` can cancel it.
struct ConnectPid;

impl ConnectPid {
    fn create() -> Result<ConnectPid, String> {
        write_run_file(CONNECT_PID, &format!("{}\n", std::process::id()))?;
        Ok(ConnectPid)
    }
}

impl Drop for ConnectPid {
    fn drop(&mut self) {
        let _ = fs::remove_file(CONNECT_PID);
    }
}

fn is_connect_helper(pid: libc::pid_t) -> bool {
    let same_exe = match (fs::read_link("/proc/self/exe"), fs::read_link(format!("/proc/{pid}/exe"))) {
        (Ok(me), Ok(other)) => me == other,
        _ => false,
    };
    same_exe
        && fs::read(format!("/proc/{pid}/cmdline"))
            .is_ok_and(|c| cmdline_args(&c).get(1).is_some_and(|a| *a == b"connect"))
}

fn cancel_running_connect() {
    let Some(pid) = fs::read_to_string(CONNECT_PID).ok().and_then(|t| t.trim().parse::<libc::pid_t>().ok()) else {
        return;
    };
    if pid <= 1 || u32::try_from(pid).ok() == Some(std::process::id()) || !is_connect_helper(pid) {
        return;
    }
    emit("@@STEP Cancelling the connection attempt");
    unsafe { libc::kill(pid, libc::SIGTERM) };
    wait_until(CANCEL_WAIT, || !is_connect_helper(pid));
}

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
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
    timeout: Duration,
    on_line: impl FnMut(&str),
) -> Result<i32, String> {
    verify_cli()?;
    let uid = caller.uid.to_string();
    let gid = caller.gid.to_string();
    let mut env: Vec<(&str, &str)> = if caller.maintenance {
        vec![("HOME", "/root"), ("USER", "root"), ("LOGNAME", "root")]
    } else {
        vec![
            ("HOME", "/root"),
            ("USER", &caller.name),
            ("LOGNAME", &caller.name),
            ("SUDO_USER", &caller.name),
            ("SUDO_UID", &uid),
            ("SUDO_GID", &gid),
        ]
    };
    env.extend_from_slice(extra_env);
    run_on_pty(CLI_PATH, args, stdin_data, &env, timeout, on_line)
}

/// A pseudo terminal (master, slave), both close-on-exec.
fn open_pty() -> Result<(OwnedFd, OwnedFd), String> {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    let ws = libc::winsize { ws_row: 50, ws_col: 250, ws_xpixel: 0, ws_ypixel: 0 };
    let rc = unsafe { libc::openpty(&raw mut master, &raw mut slave, std::ptr::null_mut(), std::ptr::null(), &raw const ws) };
    if rc != 0 {
        return Err(format!("openpty failed: {}", io::Error::last_os_error()));
    }
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    for fd in [&master, &slave] {
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(format!("fcntl failed: {}", io::Error::last_os_error()));
        }
    }
    Ok((master, slave))
}

fn run_on_pty(
    program: &str,
    args: &[String],
    stdin_data: Option<&str>,
    env: &[(&str, &str)],
    timeout: Duration,
    mut on_line: impl FnMut(&str),
) -> Result<i32, String> {
    let (master, slave) = open_pty()?;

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
            // Detach from any controlling terminal of the caller; the CLI
            // becomes a process group leader that can be stopped as a whole.
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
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

    let mut reader = File::from(master);
    let deadline = Instant::now() + timeout;
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut exited_at: Option<Instant> = None;
    let mut status_code: Option<i32> = None;
    let mut failure: Option<&str> = None;

    loop {
        if cancelled() {
            failure = Some(CANCELLED_MSG);
            break;
        }
        if Instant::now() >= deadline {
            failure = Some(TIMEOUT_MSG);
            break;
        }
        let mut pfd = libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ready = unsafe { libc::poll(&raw mut pfd, 1, 200) };
        if ready > 0 && (pfd.revents & libc::POLLIN) != 0 {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    deliver_lines(&mut pending, &mut on_line);
                }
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
        if exited_at.is_some_and(|t| t.elapsed() > Duration::from_millis(700)) {
            break;
        }
    }
    let text = clean_line(&String::from_utf8_lossy(&pending));
    if !text.trim().is_empty() {
        on_line(&text);
    }
    // The pty is closed: wait for the CLI itself within the same deadline.
    while failure.is_none() && status_code.is_none() {
        match child.try_wait() {
            Ok(Some(st)) => status_code = Some(st.code().unwrap_or(1)),
            Ok(None) if cancelled() => failure = Some(CANCELLED_MSG),
            Ok(None) if Instant::now() >= deadline => failure = Some(TIMEOUT_MSG),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => status_code = Some(1),
        }
    }
    if let Some(msg) = failure {
        if status_code.is_none() {
            stop_process_group(&mut child);
        }
        return Err(msg.into());
    }
    Ok(status_code.unwrap_or(1))
}

/// Hands every complete line to `on_line`; an overlong line is cut at `MAX_LINE`.
fn deliver_lines(pending: &mut Vec<u8>, on_line: &mut impl FnMut(&str)) {
    while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
        let line: Vec<u8> = pending.drain(..=pos).collect();
        on_line(&clean_line(&String::from_utf8_lossy(&line)));
    }
    if pending.len() > MAX_LINE {
        let line = std::mem::take(pending);
        on_line(&clean_line(&String::from_utf8_lossy(&line)));
    }
}

/// SIGTERM to the CLI's process group, SIGKILL when it is still there after 2 s.
fn stop_process_group(child: &mut Child) {
    let Ok(pgid) = libc::pid_t::try_from(child.id()) else { return };
    unsafe { libc::killpg(pgid, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unsafe { libc::killpg(pgid, libc::SIGKILL) };
    let _ = child.wait();
}

/// Refuses a file that an unprivileged user could have replaced: the file and
/// every directory above it (before and after resolving symlinks) must be
/// owned by root and not writable by others (sticky directories excepted).
fn verify_root_owned(path: &str) -> Result<(), String> {
    let refuse = |p: &Path| format!("refusing to run {}: it must be owned by root and not writable by others", p.display());
    let real = fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let leaf = fs::metadata(&real).map_err(|e| format!("{}: {e}", real.display()))?;
    if !leaf.is_file() || leaf.uid() != 0 || leaf.mode() & 0o022 != 0 {
        return Err(refuse(&real));
    }
    for dir in Path::new(path).ancestors().skip(1).chain(real.ancestors().skip(1)) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let meta = fs::metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let writable = meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0;
        if meta.uid() != 0 || writable {
            return Err(refuse(dir));
        }
    }
    Ok(())
}

fn verify_cli() -> Result<(), String> {
    if fs::symlink_metadata(CLI_PATH).is_err() {
        return Err(format!("the CyberGhost CLI is not installed ({CLI_PATH})"));
    }
    verify_root_owned(CLI_PATH)?;
    // OpenVPN runs this hook as root.
    if fs::symlink_metadata(RESOLVED_HOOK).is_ok() {
        verify_root_owned(RESOLVED_HOOK)?;
    }
    Ok(())
}

/// System tools are only taken from the distribution's directories.
fn system_binary(name: &str) -> Option<String> {
    SYSTEM_BIN_DIRS.iter().map(|d| format!("{d}/{name}")).find(|p| Path::new(p).is_file())
}

fn system_command(name: &str) -> Option<Command> {
    let mut cmd = Command::new(system_binary(name)?);
    cmd.env_clear().env("PATH", SAFE_PATH).env("LC_ALL", "C").stdin(Stdio::null()).current_dir("/");
    Some(cmd)
}

fn run_quiet(name: &str, args: &[&str]) -> bool {
    system_command(name).is_some_and(|mut cmd| {
        cmd.args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn run_output(name: &str, args: &[&str]) -> Option<String> {
    let out = system_command(name)?.args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---------------------------------------------------------------------------
// VPN state detection
// ---------------------------------------------------------------------------

fn wireguard_up() -> bool {
    Path::new(&format!("/sys/class/net/{WG_IFACE}")).exists()
}

fn cmdline_args(raw: &[u8]) -> Vec<&[u8]> {
    let raw = raw.strip_suffix(b"\0").unwrap_or(raw);
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split(|b| *b == 0).collect()
}

fn cmdline_value(raw: &[u8], flag: &str) -> Option<String> {
    cmdline_args(raw)
        .windows(2)
        .find(|w| w[0] == flag.as_bytes())
        .and_then(|w| std::str::from_utf8(w[1]).ok())
        .map(str::to_string)
}

/// The CLI starts OpenVPN with `--cd /usr/local/cyberghost/openvpn`.
fn is_cyberghost_openvpn_cmdline(raw: &[u8]) -> bool {
    cmdline_args(raw).windows(2).any(|w| w[0] == b"--cd" && w[1] == OPENVPN_CD.as_bytes())
}

fn is_system_uid(uid: u32) -> bool {
    uid < 1000 || uid == 65534
}

/// Checks the uids of a /proc/<pid>/status. The owner of /proc/<pid> is not
/// used: any process can make itself non-dumpable, which shows it as root.
fn owned_by_system(status: &str) -> bool {
    status.lines().find_map(|l| l.strip_prefix("Uid:")).is_some_and(|rest| {
        let ids: Vec<u32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        ids.len() >= 2 && ids.iter().all(|u| is_system_uid(*u))
    })
}

/// OpenVPN processes started by the CyberGhost CLI (a regular user cannot
/// start a look-alike: it would not run under a system uid).
fn cyberghost_openvpn_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else { return pids };
    for e in entries.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if comm.trim_end() != "openvpn" {
            continue;
        }
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        if is_cyberghost_openvpn_cmdline(&cmdline) && owned_by_system(&status) {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

fn cg_tunnel_up() -> bool {
    wireguard_up() || !cyberghost_openvpn_pids().is_empty()
}

fn iface_exists(name: &str) -> bool {
    valid_iface(name) && Path::new(&format!("/sys/class/net/{name}")).exists()
}

/// The `iff:` line of the fdinfo of a /dev/net/tun descriptor.
fn iface_from_fdinfo(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("iff:"))
        .map(str::trim)
        .filter(|n| valid_iface(n))
        .map(str::to_string)
}

/// "TUN/TAP device tun0 opened", or "DCO device tun0 opened" with data channel offload.
fn iface_from_openvpn_log(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let rest = line.trim_end().strip_suffix(" opened")?;
        let (head, name) = rest.rsplit_once(' ')?;
        (head.ends_with("device") && valid_iface(name)).then(|| name.to_string())
    })
}

fn tun_fd_iface(pid: i32) -> Option<String> {
    for e in fs::read_dir(format!("/proc/{pid}/fd")).ok()?.flatten() {
        if !fs::read_link(e.path()).is_ok_and(|t| t == Path::new("/dev/net/tun")) {
            continue;
        }
        let info = fs::read_to_string(format!("/proc/{pid}/fdinfo/{}", e.file_name().to_string_lossy())).unwrap_or_default();
        if let Some(name) = iface_from_fdinfo(&info) {
            return Some(name);
        }
    }
    None
}

fn numbered_tun_interfaces() -> Vec<String> {
    let mut list: Vec<String> = fs::read_dir("/sys/class/net")
        .map_or_default(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.strip_prefix("tun").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
                .collect()
        });
    list.sort();
    list
}

fn safe_log_path(path: &str) -> bool {
    let p = Path::new(path);
    p.starts_with(LOG_ROOT) && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// The last 256 KiB of a CyberGhost OpenVPN log.
fn read_log_tail(path: &str) -> Option<String> {
    if !safe_log_path(path) {
        return None;
    }
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    f.seek(SeekFrom::Start(meta.len().saturating_sub(LOG_TAIL))).ok()?;
    let mut data = Vec::new();
    f.take(LOG_TAIL).read_to_end(&mut data).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// The log named by the `--log` argument of a CyberGhost OpenVPN process.
fn openvpn_log(pid: i32) -> Option<String> {
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    read_log_tail(&cmdline_value(&cmdline, "--log")?)
}

fn openvpn_iface(pid: i32) -> Option<String> {
    if let Some(name) = tun_fd_iface(pid).filter(|n| iface_exists(n)) {
        return Some(name);
    }
    if let Some(name) = openvpn_log(pid).and_then(|t| iface_from_openvpn_log(&t)).filter(|n| iface_exists(n)) {
        return Some(name);
    }
    if let Some(t) = read_tunnel_file() {
        if t.protocol == "openvpn" && t.pid == pid && iface_exists(&t.iface) {
            return Some(t.iface);
        }
    }
    numbered_tun_interfaces().into_iter().next()
}

/// The interface and OpenVPN pid (0 for WireGuard) of the CyberGhost tunnel.
fn current_tunnel(protocol: &str) -> Option<(String, i32)> {
    if protocol == "wireguard" {
        wireguard_up().then(|| (WG_IFACE.to_string(), 0))
    } else {
        let pid = *cyberghost_openvpn_pids().first()?;
        openvpn_iface(pid).map(|iface| (iface, pid))
    }
}

fn other_wireguard_up() -> bool {
    fs::read_dir("/sys/class/net")
        .is_ok_and(|rd| {
            rd.flatten().any(|e| {
                e.file_name() != WG_IFACE
                    && fs::read_to_string(e.path().join("uevent")).is_ok_and(|u| u.contains("DEVTYPE=wireguard"))
            })
        })
}

fn print_status() {
    let ks = if Path::new(KS_MARKER).exists() { "on" } else { "off" };
    if wireguard_up() {
        emit(&format!("@@STATUS up wireguard {WG_IFACE} killswitch={ks}"));
    } else if let Some(pid) = cyberghost_openvpn_pids().first() {
        let iface = openvpn_iface(*pid).unwrap_or_else(|| "tun0".into());
        emit(&format!("@@STATUS up openvpn {iface} killswitch={ks}"));
    } else {
        emit(&format!("@@STATUS down - - killswitch={ks}"));
    }
}

// ---------------------------------------------------------------------------
// Tunnel record
// ---------------------------------------------------------------------------

/// Written after a successful connect: `<protocol> <iface> <openvpn-pid|0> <wg-fwmark|0>`.
struct TunnelInfo {
    protocol: String,
    iface: String,
    pid: i32,
    fwmark: u32,
}

fn parse_tunnel_file(text: &str) -> Option<TunnelInfo> {
    let mut fields = text.split_whitespace();
    let protocol = fields.next().filter(|p| matches!(*p, "openvpn" | "wireguard"))?;
    let iface = fields.next().filter(|i| valid_iface(i))?;
    let pid = fields.next()?.parse().ok()?;
    let fwmark = fields.next()?.parse().ok()?;
    Some(TunnelInfo { protocol: protocol.into(), iface: iface.into(), pid, fwmark })
}

fn read_tunnel_file() -> Option<TunnelInfo> {
    parse_tunnel_file(&fs::read_to_string(TUNNEL_FILE).ok()?)
}

fn write_tunnel_file(protocol: &str, iface: &str, pid: i32, fwmark: u32) {
    if let Err(e) = write_run_file(TUNNEL_FILE, &format!("{protocol} {iface} {pid} {fwmark}\n")) {
        warn(&format!("Cannot record the tunnel: {e}"));
    }
}

fn remove_tunnel_file() {
    let _ = fs::remove_file(TUNNEL_FILE);
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn connect(caller: &Caller, args: &[String]) -> Result<i32, String> {
    let o = parse_connect(args)?;
    caller.require_user()?;
    install_cancel_handler();
    let _lock = acquire_lock().inspect_err(|_| {
        if cancelled() {
            emit("@@CANCELLED");
        }
    })?;
    let _pid = ConnectPid::create()?;
    check_cg_home(caller)?;
    verify_cli()?;

    let was_blocking = Path::new(KS_MARKER).exists();
    let mut ks_error = None;
    if o.killswitch || was_blocking {
        // Only root (the CLI, OpenVPN, wg-quick, resolvectl) and the local DNS
        // resolvers may reach the network while the tunnel is being set up.
        let uids = resolver_uids();
        let tunnel = (o.protocol == "wireguard").then_some(WG_IFACE);
        match killswitch_load(&KsState::Connecting { tunnel, resolver_uids: &uids }, o.allow_lan, &o.protocol) {
            Ok(_) => emit("@@KILLSWITCH connecting"),
            Err(e) => {
                warn(&format!("Kill switch could not be enabled: {e}"));
                ks_error = Some(e);
            }
        }
    }

    let attempt = if cancelled() { Err(CANCELLED_MSG.to_string()) } else { connect_attempt(caller, &o) };
    match attempt {
        Ok((iface, pid)) if !cancelled() => {
            connect_established(&o, was_blocking, &iface, pid, ks_error.as_deref());
            emit(&format!("@@RESULT ok {} {iface}", o.protocol));
            Ok(0)
        }
        other => {
            connect_failed(&o, was_blocking);
            if cancelled() {
                emit("@@CANCELLED");
                emit(&format!("@@RESULT fail {CANCELLED_MSG}"));
            } else {
                emit(&format!("@@RESULT fail {}", clean_line(&other.err().unwrap_or_default())));
            }
            Ok(1)
        }
    }
}

fn connect_attempt(caller: &Caller, o: &ConnectOptions) -> Result<(String, i32), String> {
    if cg_tunnel_up() {
        emit("@@STEP Closing the current connection");
        if let Err(e) = run_cli(caller, &["--stop".into()], None, &[], STOP_TIMEOUT, relay) {
            if cancelled() {
                return Err(e);
            }
            warn(&format!("The CyberGhost CLI could not stop the connection: {e}"));
        }
    }
    stop_cyberghost_tunnels();
    repair_network();
    remove_tunnel_file();
    save_ipv6_state();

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
    let code = run_cli(caller, &cli_args, None, &[], CONNECT_TIMEOUT, |line| {
        relay(line);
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
        push_capped(&mut transcript, line);
    })?;

    // Give the interface a moment to appear.
    let mut tunnel = None;
    wait_until(Duration::from_secs(3), || {
        tunnel = current_tunnel(&o.protocol);
        tunnel.is_some() || cancelled()
    });
    if cancelled() {
        return Err(CANCELLED_MSG.into());
    }
    let established = transcript.iter().any(|l| l.contains("connection established"));
    match tunnel {
        Some(t) if established || code == 0 => Ok(t),
        _ => Err(failure_message(&transcript)),
    }
}

fn connect_established(o: &ConnectOptions, was_blocking: bool, iface: &str, pid: i32, ks_error: Option<&str>) {
    if let Err(e) = nft_apply(&v6guard_rules(iface, o.allow_lan)) {
        warn(&format!("IPv6 leak protection could not be enabled: {e}"));
    }
    let fwmark = if o.protocol == "wireguard" { wg_fwmark() } else { None };
    if o.killswitch {
        let endpoints = if o.protocol == "wireguard" { wg_endpoints() } else { openvpn_endpoints(pid) };
        let state = KsState::Connected { tunnel: iface, endpoints: &endpoints, fwmark };
        match killswitch_load(&state, o.allow_lan, &o.protocol) {
            Ok(detail) => {
                emit(&format!("@@KILLSWITCH on {detail}"));
                if state.reduced() {
                    warn("The kill switch runs in reduced mode (the VPN server address could not be determined): programs running as root can still bypass the tunnel.");
                }
            }
            Err(e) => {
                killswitch_remove();
                emit("@@KILLSWITCH off");
                if ks_error != Some(e.as_str()) {
                    warn(&format!("Kill switch could not be enabled: {e}"));
                }
            }
        }
    } else if was_blocking {
        killswitch_remove();
        emit("@@KILLSWITCH off");
    }
    write_tunnel_file(&o.protocol, iface, pid, fwmark.unwrap_or(0));
}

fn connect_failed(o: &ConnectOptions, was_blocking: bool) {
    stop_cyberghost_tunnels();
    if was_blocking {
        if let Err(e) = killswitch_load(&KsState::Blocked, o.allow_lan, &o.protocol) {
            warn(&format!("Kill switch could not be enabled: {e}"));
        }
        emit("@@KILLSWITCH blocked");
    } else {
        killswitch_remove();
        emit("@@KILLSWITCH off");
    }
    network_down_cleanup();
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
        }).map_or_else(|| "The VPN connection could not be established.".to_string(), |l| l.chars().take(300).collect())
}

fn disconnect(caller: &Caller) -> Result<i32, String> {
    cancel_running_connect();
    let _lock = acquire_lock()?;
    emit("@@STEP Disconnecting");
    let had_ks = Path::new(KS_MARKER).exists();
    if cg_tunnel_up() {
        // An unsafe home directory must not prevent disconnecting.
        let root = Caller::root();
        let cli_caller = if caller.maintenance || check_cg_home(caller).is_ok() { caller } else { &root };
        if let Err(e) = run_cli(cli_caller, &["--stop".into()], None, &[], STOP_TIMEOUT, relay) {
            warn(&format!("The CyberGhost CLI could not stop the connection: {e}"));
        }
    }
    stop_cyberghost_tunnels();
    if cg_tunnel_up() {
        emit("@@RESULT fail A VPN tunnel is still active.");
        return Ok(1);
    }
    if had_ks {
        killswitch_remove();
        emit("@@KILLSWITCH off");
    }
    network_down_cleanup();
    emit("@@RESULT ok");
    Ok(0)
}

fn killswitch_off() -> Result<i32, String> {
    let _lock = acquire_lock()?;
    killswitch_remove();
    if !cg_tunnel_up() {
        network_down_cleanup();
    }
    emit("@@KILLSWITCH off");
    emit("@@RESULT ok");
    Ok(0)
}

/// Repairs what a lost tunnel leaves behind; never touches the kill switch.
fn cleanup() -> Result<i32, String> {
    let _lock = acquire_lock()?;
    if !cg_tunnel_up() {
        network_down_cleanup();
    }
    emit("@@RESULT ok");
    Ok(0)
}

// ---------------------------------------------------------------------------
// Network repair
// ---------------------------------------------------------------------------

/// Stops only the CyberGhost tunnels (other VPNs are left alone).
fn stop_cyberghost_tunnels() {
    if wireguard_up() {
        run_quiet("wg-quick", &["down", WG_IFACE]);
    }
    for pid in cyberghost_openvpn_pids() {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    wait_until(Duration::from_secs(3), || !cg_tunnel_up());
}

fn network_down_cleanup() {
    v6guard_remove();
    repair_network();
    remove_tunnel_file();
}

/// A resolv.conf written by the CLI only holds "nameserver" lines (no
/// comments, no search domains); system tools always add a header.
fn looks_like_cli_resolv_conf(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    !lines.is_empty() && lines.iter().all(|l| l.starts_with("nameserver "))
}

/// Undoes what an abruptly lost tunnel leaves behind (the CLI's down hooks did
/// not run): DNS pointing at the VPN resolver, wg-quick policy rules and the
/// IPv6 sysctls the CLI changed.
fn repair_network() {
    let wg = wireguard_up();
    let ovpn = !cyberghost_openvpn_pids().is_empty();
    if !wg {
        restore_wg_resolv_conf();
        remove_wg_quick_rules();
    }
    if !wg && !ovpn {
        restore_openvpn_resolv_conf();
        restore_ipv6_state();
    }
}

/// wg-quick PostDown without systemd-resolved.
fn restore_wg_resolv_conf() {
    let resolv = Path::new("/etc/resolv.conf");
    let backup = Path::new("/etc/resolv.conf.wgcg");
    if let Ok(saved) = fs::read(backup) {
        let current = fs::read_to_string(resolv).unwrap_or_default();
        if looks_like_cli_resolv_conf(&current) {
            let _ = fs::write(resolv, saved);
        }
        let _ = fs::remove_file(backup);
    }
}

fn remove_wg_quick_rules() {
    // wg-quick numbers its routing table (= fwmark) from 51820 for every
    // tunnel: leave the rules alone while another WireGuard interface is up.
    if !other_wireguard_up() {
        let table = read_tunnel_file()
            .filter(|t| t.protocol == "wireguard" && t.fwmark != 0)
            .map_or(WG_DEFAULT_TABLE, |t| t.fwmark)
            .to_string();
        let rules: [&[&str]; 2] = [&["not", "fwmark", &table, "table", &table], &["table", "main", "suppress_prefixlength", "0"]];
        for family in ["-4", "-6"] {
            for rule in rules {
                let args = [&[family, "rule", "delete"][..], rule].concat();
                for _ in 0..8 {
                    if !run_quiet("ip", &args) {
                        break;
                    }
                }
            }
        }
    }
    let _ = nft_remove_table("ip", "wg-quick-cyberghost");
    let _ = nft_remove_table("ip6", "wg-quick-cyberghost");
}

/// update-systemd-resolved "down" without systemd-resolved.
fn restore_openvpn_resolv_conf() {
    let resolv = Path::new("/etc/resolv.conf");
    let backup = Path::new("/etc/resolv.conf.cyberghost");
    let Ok(meta) = fs::symlink_metadata(backup) else { return };
    let current = fs::read_to_string(resolv).unwrap_or_default();
    if looks_like_cli_resolv_conf(&current) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(resolv);
            let _ = fs::rename(backup, resolv);
        } else if meta.is_file() {
            if let Ok(saved) = fs::read(backup) {
                if fs::write(resolv, saved).is_ok() {
                    let _ = fs::remove_file(backup);
                }
            }
        }
    } else if meta.is_file() {
        // A stale copy would later be restored over a newer resolv.conf; without
        // it the CLI's next "up" hook takes a fresh copy.
        let _ = fs::remove_file(backup);
    }
}

fn read_ipv6_sysctl(key: &str) -> Option<String> {
    let v = fs::read_to_string(format!("/proc/sys/net/ipv6/conf/{key}/disable_ipv6")).ok()?;
    let v = v.trim();
    matches!(v, "0" | "1").then(|| v.to_string())
}

/// Remembers the IPv6 sysctls before the CLI changes them.
fn save_ipv6_state() {
    if Path::new(IPV6_SAVED).exists() || cg_tunnel_up() {
        return;
    }
    if let (Some(all), Some(default)) = (read_ipv6_sysctl("all"), read_ipv6_sysctl("default")) {
        if let Err(e) = write_run_file(IPV6_SAVED, &format!("all={all}\ndefault={default}\n")) {
            warn(&format!("Cannot save the IPv6 settings: {e}"));
        }
    }
}

fn parse_ipv6_saved(text: &str) -> Vec<(&str, &str)> {
    let mut values: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|l| l.trim().split_once('='))
        .filter(|(k, v)| matches!(*k, "all" | "default") && matches!(*v, "0" | "1"))
        .collect();
    // Writing "all" also resets "default", so it goes first.
    values.sort_by_key(|(k, _)| *k != "all");
    values
}

fn restore_ipv6_state() {
    let Ok(text) = fs::read_to_string(IPV6_SAVED) else { return };
    for (key, value) in parse_ipv6_saved(&text) {
        let _ = fs::write(format!("/proc/sys/net/ipv6/conf/{key}/disable_ipv6"), value);
    }
    let _ = fs::remove_file(IPV6_SAVED);
}

// ---------------------------------------------------------------------------
// Kill switch and IPv6 guard (nftables)
// ---------------------------------------------------------------------------

enum KsState<'a> {
    /// The CLI is (re)connecting: root and the local DNS resolvers may go out.
    Connecting { tunnel: Option<&'a str>, resolver_uids: &'a [u32] },
    /// Only the tunnel and the VPN server; reduced mode when the server is unknown.
    Connected { tunnel: &'a str, endpoints: &'a [String], fwmark: Option<u32> },
    /// The tunnel is gone and the kill switch stays: nothing but the LAN.
    Blocked,
}

impl KsState<'_> {
    fn tunnel(&self) -> Option<&str> {
        match self {
            KsState::Connecting { tunnel, .. } => *tunnel,
            KsState::Connected { tunnel, .. } => Some(*tunnel),
            KsState::Blocked => None,
        }
        .filter(|t| valid_iface(t))
    }

    fn reduced(&self) -> bool {
        matches!(self, KsState::Connected { endpoints, fwmark: None, .. } if endpoints.is_empty())
    }

    /// Second field of the marker file and of `@@KILLSWITCH on`.
    fn detail(&self) -> String {
        match self {
            KsState::Connecting { .. } => "connecting".into(),
            KsState::Blocked => "blocked".into(),
            KsState::Connected { endpoints, fwmark, .. } => {
                if !endpoints.is_empty() {
                    endpoints.join(",")
                } else if fwmark.is_some() {
                    "fwmark".into()
                } else {
                    "reduced".into()
                }
            }
        }
    }
}

/// Atomic replacement of the kill-switch table for `state`.
fn killswitch_rules(state: &KsState, allow_lan: bool) -> String {
    let t = KS_TABLE;
    let mut r = String::new();
    let _ = writeln!(r, "table inet {t}\ndelete table inet {t}\ntable inet {t} {{");
    let _ = writeln!(r, "  set private4 {{\n    type ipv4_addr; flags interval;\n    elements = {{ {PRIVATE4} }}\n  }}");
    let _ = writeln!(r, "  set private6 {{\n    type ipv6_addr; flags interval;\n    elements = {{ {PRIVATE6} }}\n  }}");
    if allow_lan {
        // DNS must not go to LAN resolvers outside the tunnel.
        let _ = writeln!(r, "  chain lan {{\n    {DNS_PORTS} drop\n    ip daddr @private4 accept\n    ip6 daddr @private6 accept\n  }}");
    }

    r.push_str("  chain output {\n    type filter hook output priority -10; policy drop;\n");
    r.push_str("    oifname \"lo\" accept\n    udp sport 68 udp dport 67 accept\n    udp sport 546 udp dport 547 accept\n");
    let _ = writeln!(r, "    {ICMPV6_LOCAL} accept");
    if let Some(tun) = state.tunnel() {
        let _ = writeln!(r, "    oifname \"{tun}\" accept");
    }
    match state {
        KsState::Connecting { resolver_uids, .. } => {
            r.push_str("    meta skuid 0 accept\n");
            if !resolver_uids.is_empty() {
                let uids: Vec<String> = resolver_uids.iter().map(u32::to_string).collect();
                let _ = writeln!(r, "    meta skuid {{ {} }} {DNS_PORTS} accept", uids.join(", "));
            }
        }
        KsState::Connected { endpoints, fwmark, .. } => {
            for ep in endpoints.iter().filter_map(|e| e.parse::<IpAddr>().ok()) {
                let family = if ep.is_ipv6() { "ip6" } else { "ip" };
                let _ = writeln!(r, "    {family} daddr {ep} accept");
            }
            if let Some(mark) = fwmark {
                let _ = writeln!(r, "    meta mark {mark:#x} accept");
            }
            if state.reduced() {
                r.push_str("    meta skuid 0 accept\n");
            }
        }
        KsState::Blocked => {}
    }
    if allow_lan {
        r.push_str("    jump lan\n");
    }
    r.push_str("  }\n");

    // Forwarded traffic (containers, VMs) only leaves through the tunnel.
    // Private destinations stay reachable so the virtual networks of
    // containers and VMs keep working.
    r.push_str("  chain forward {\n    type filter hook forward priority -10; policy drop;\n");
    if let Some(tun) = state.tunnel() {
        let _ = writeln!(r, "    oifname \"{tun}\" accept\n    iifname \"{tun}\" ct state established,related accept");
    }
    let _ = writeln!(r, "    {DNS_PORTS} drop\n    ip daddr @private4 accept\n    ip6 daddr @private6 accept\n  }}\n}}");
    r
}

/// The tunnel is IPv4 only: IPv6 may only stay on the link (or the LAN).
fn v6guard_rules(tunnel: &str, allow_lan: bool) -> String {
    let t = V6_TABLE;
    let tunnel = if valid_iface(tunnel) { tunnel } else { "lo" };
    let local = if allow_lan { "fe80::/10, ff00::/8, fc00::/7" } else { "fe80::/10, ff00::/8" };
    let mut r = String::new();
    let _ = writeln!(r, "table inet {t}\ndelete table inet {t}\ntable inet {t} {{");
    let _ = writeln!(r, "  set local6 {{\n    type ipv6_addr; flags interval;\n    elements = {{ {local} }}\n  }}");
    let _ = writeln!(r, "  set forward6 {{\n    type ipv6_addr; flags interval;\n    elements = {{ {PRIVATE6} }}\n  }}");
    let _ = writeln!(
        r,
        "  chain output {{\n    type filter hook output priority -5; policy accept;\n    meta nfproto != ipv6 accept\n    \
         oifname {{ \"lo\", \"{tunnel}\" }} accept\n    ip6 daddr @local6 accept\n    {ICMPV6_LOCAL} accept\n    \
         reject with icmpv6 type admin-prohibited\n  }}"
    );
    let _ = writeln!(
        r,
        "  chain forward {{\n    type filter hook forward priority -5; policy accept;\n    meta nfproto != ipv6 accept\n    \
         oifname \"{tunnel}\" accept\n    iifname \"{tunnel}\" ct state established,related accept\n    \
         ip6 daddr @forward6 accept\n    drop\n  }}\n}}"
    );
    r
}

fn nft_apply(script: &str) -> Result<(), String> {
    let mut cmd = system_command("nft").ok_or("nftables (nft) is not installed")?;
    let mut child = cmd
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run nft: {e}"))?;
    let written = child.stdin.take().map(|mut stdin| stdin.write_all(script.as_bytes()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if let Some(Err(e)) = written {
        return Err(format!("cannot run nft: {e}"));
    }
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let first = stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("nft failed");
    Err(clean_line(first).chars().take(300).collect())
}

fn nft_remove_table(family: &str, table: &str) -> Result<(), String> {
    nft_apply(&format!("table {family} {table}\ndelete table {family} {table}\n"))
}

fn killswitch_load(state: &KsState, allow_lan: bool, protocol: &str) -> Result<String, String> {
    nft_apply(&killswitch_rules(state, allow_lan))?;
    let detail = state.detail();
    write_run_file(KS_MARKER, &format!("{protocol} {detail}\n"))?;
    Ok(detail)
}

fn killswitch_remove() {
    let _ = nft_remove_table("inet", KS_TABLE);
    let _ = fs::remove_file(KS_MARKER);
}

fn v6guard_remove() {
    let _ = nft_remove_table("inet", V6_TABLE);
}

fn resolver_uids() -> Vec<u32> {
    let mut uids: Vec<u32> = RESOLVER_USERS.iter().filter_map(|n| lookup_uid(n)).filter(|u| *u != 0).collect();
    uids.sort_unstable();
    uids.dedup();
    uids
}

// ---------------------------------------------------------------------------
// VPN server endpoints
// ---------------------------------------------------------------------------

/// IPv4-mapped IPv6 addresses become IPv4; unspecified and loopback are dropped.
fn normalize_ip(text: &str) -> Option<String> {
    let ip = match text.trim().parse::<IpAddr>().ok()? {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    };
    (!ip.is_unspecified() && !ip.is_loopback()).then(|| ip.to_string())
}

fn push_unique(list: &mut Vec<String>, ip: Option<String>) {
    if let Some(ip) = ip {
        if !list.contains(&ip) {
            list.push(ip);
        }
    }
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
                addr.rsplit_once(':').map_or(addr, |(h, _)| h)
            } else {
                addr.split(':').next().unwrap_or("")
            };
            push_unique(&mut found, normalize_ip(host));
            if found.len() >= 2 {
                break;
            }
        }
    }
    found
}

/// An address of /proc/net/{tcp,udp}[6]: hex words in host byte order, hex port.
fn parse_proc_net_addr(field: &str) -> Option<String> {
    let (addr, port) = field.split_once(':')?;
    if u16::from_str_radix(port, 16).ok()? == 0 {
        return None;
    }
    let ip = match addr.len() {
        8 => IpAddr::V4(Ipv4Addr::from(u32::from_str_radix(addr, 16).ok()?.to_ne_bytes())),
        32 => {
            let mut bytes = [0u8; 16];
            for (i, chunk) in bytes.chunks_mut(4).enumerate() {
                let word = u32::from_str_radix(addr.get(i * 8..i * 8 + 8)?, 16).ok()?;
                chunk.copy_from_slice(&word.to_ne_bytes());
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    normalize_ip(&ip.to_string())
}

/// Remote addresses of the sockets with the given inodes.
fn remotes_from_proc_net(text: &str, inodes: &[u64]) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || !fields[9].parse::<u64>().is_ok_and(|i| inodes.contains(&i)) {
            continue;
        }
        push_unique(&mut found, parse_proc_net_addr(fields[2]));
    }
    found
}

fn socket_inodes(pid: i32) -> Vec<u64> {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map_or_default(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let target = fs::read_link(e.path()).ok()?;
                    target.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
                })
                .collect()
        })
}

/// The server a CyberGhost OpenVPN process talks to: its connected sockets,
/// else the peer named in its log.
fn openvpn_endpoints(pid: i32) -> Vec<String> {
    let mut found = Vec::new();
    let inodes = socket_inodes(pid);
    if !inodes.is_empty() {
        for table in ["udp", "udp6", "tcp", "tcp6"] {
            if let Ok(text) = fs::read_to_string(format!("/proc/{pid}/net/{table}")) {
                for ip in remotes_from_proc_net(&text, &inodes) {
                    push_unique(&mut found, Some(ip));
                }
            }
        }
    }
    if found.is_empty() {
        if let Some(log) = openvpn_log(pid) {
            found = endpoints_from_openvpn_log(&log);
        }
    }
    found
}

/// "203.0.113.5:51820" or "[2001:db8::1]:51820".
fn endpoint_host(ep: &str) -> Option<&str> {
    match ep.strip_prefix('[') {
        Some(rest) => rest.split(']').next(),
        None => ep.rsplit_once(':').map(|(h, _)| h),
    }
}

fn wg_endpoints() -> Vec<String> {
    let mut found = Vec::new();
    for line in run_output("wg", &["show", WG_IFACE, "endpoints"]).unwrap_or_default().lines() {
        push_unique(&mut found, line.split_whitespace().nth(1).and_then(endpoint_host).and_then(normalize_ip));
    }
    found
}

/// `wg show <iface> fwmark` prints "0xca6c" (or a decimal value) or "off".
fn parse_fwmark(text: &str) -> Option<u32> {
    let t = text.trim();
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => t.parse().ok()?,
    };
    (value != 0).then_some(value)
}

fn wg_fwmark() -> Option<u32> {
    run_output("wg", &["show", WG_IFACE, "fwmark"]).as_deref().and_then(parse_fwmark)
}

// ---------------------------------------------------------------------------
// User configuration
// ---------------------------------------------------------------------------

/// Runs `f` with the effective uid/gid of the caller, so file operations inside
/// the user's home directory cannot be redirected by symlinks to root files.
fn as_user<T>(caller: &Caller, f: impl FnOnce() -> T) -> Result<T, String> {
    unsafe {
        if libc::setegid(caller.gid) != 0 {
            return Err(format!("setegid failed: {}", io::Error::last_os_error()));
        }
        if libc::seteuid(caller.uid) != 0 {
            let err = io::Error::last_os_error();
            if libc::setegid(0) != 0 {
                std::process::abort();
            }
            return Err(format!("seteuid failed: {err}"));
        }
    }
    let out = f();
    unsafe {
        if libc::seteuid(0) != 0 || libc::setegid(0) != 0 {
            std::process::abort();
        }
    }
    Ok(out)
}

fn home_error(caller: &Caller) -> String {
    format!(
        "the CyberGhost CLI requires the home directory /home/{} (it is hardcoded in the CLI), a real directory owned by {}",
        caller.name, caller.name
    )
}

fn unsafe_dir_error(caller: &Caller, sub: &str) -> String {
    format!("refusing to use ~/{sub}: it must be a directory owned by {} and not writable by others", caller.name)
}

/// Path checks before the CLI (root) uses the caller's configuration.
fn check_cg_home(caller: &Caller) -> Result<(), String> {
    let home = caller.home();
    let meta = fs::symlink_metadata(&home).map_err(|_| home_error(caller))?;
    if !meta.is_dir() || meta.uid() != caller.uid {
        return Err(home_error(caller));
    }
    for sub in [".cyberghost", ".cyberghost/openvpn"] {
        match fs::symlink_metadata(format!("{home}/{sub}")) {
            Ok(m) if m.is_dir() && m.uid() == caller.uid && m.mode() & 0o022 == 0 => {}
            Ok(_) => return Err(unsafe_dir_error(caller, sub)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("{home}/{sub}: {e}")),
        }
    }
    Ok(())
}

fn open_at(dir: Option<&File>, name: &str, flags: libc::c_int, mode: libc::mode_t) -> io::Result<File> {
    let cname = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let base = dir.map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd);
    let fd = unsafe { libc::openat(base, cname.as_ptr(), flags | libc::O_CLOEXEC, mode) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn open_dir_at(dir: Option<&File>, name: &str) -> io::Result<File> {
    open_at(dir, name, libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW, 0)
}

fn open_or_create_dir(parent: &File, name: &str) -> io::Result<File> {
    match open_dir_at(Some(parent), name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let cname = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            if unsafe { libc::mkdirat(parent.as_raw_fd(), cname.as_ptr(), 0o700) } != 0 {
                return Err(io::Error::last_os_error());
            }
            open_dir_at(Some(parent), name)
        }
        other => other,
    }
}

fn owned_dir(dir: &File, caller: &Caller, private: bool) -> bool {
    dir.metadata()
        .is_ok_and(|m| m.is_dir() && m.uid() == caller.uid && (!private || m.mode() & 0o022 == 0))
}

/// Opens (creating it if needed) ~/.cyberghost as the caller, refusing symlinks
/// and directories that are not the caller's own. The descriptor is used for
/// every later file operation of the login.
fn open_cg_home(caller: &Caller) -> Result<File, String> {
    let home = caller.home();
    as_user(caller, || {
        let home_dir = open_dir_at(None, &home).map_err(|_| home_error(caller))?;
        if !owned_dir(&home_dir, caller, false) {
            return Err(home_error(caller));
        }
        let cg = open_or_create_dir(&home_dir, ".cyberghost").map_err(|_| unsafe_dir_error(caller, ".cyberghost"))?;
        if !owned_dir(&cg, caller, true) {
            return Err(unsafe_dir_error(caller, ".cyberghost"));
        }
        let ovpn = open_or_create_dir(&cg, "openvpn").map_err(|_| unsafe_dir_error(caller, ".cyberghost/openvpn"))?;
        if !owned_dir(&ovpn, caller, true) {
            return Err(unsafe_dir_error(caller, ".cyberghost/openvpn"));
        }
        Ok(cg)
    })?
}

/// config.ini, if it exists and is a plain file of the caller.
fn read_config(caller: &Caller, cg: &File) -> Result<Option<Vec<u8>>, String> {
    let refuse = || "refusing to use ~/.cyberghost/config.ini: it must be a regular file owned by you (no links, at most 64 KiB)".to_string();
    as_user(caller, || {
        let f = match open_at(Some(cg), "config.ini", libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK, 0) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(refuse()),
        };
        let meta = f.metadata().map_err(|_| refuse())?;
        if !meta.is_file() || meta.uid() != caller.uid || meta.nlink() != 1 || meta.len() > MAX_CONFIG {
            return Err(refuse());
        }
        let mut data = Vec::new();
        f.take(MAX_CONFIG).read_to_end(&mut data).map_err(|e| e.to_string())?;
        Ok(Some(data))
    })?
}

fn write_config(caller: &Caller, cg: &File, data: &[u8], create: bool) -> Result<(), String> {
    as_user(caller, || {
        let mut flags = libc::O_WRONLY | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_NONBLOCK;
        if create {
            flags |= libc::O_CREAT;
        }
        let mut f = open_at(Some(cg), "config.ini", flags, 0o600).map_err(|e| e.to_string())?;
        if !f.metadata().is_ok_and(|m| m.is_file()) {
            return Err("config.ini is not a regular file".to_string());
        }
        f.write_all(data).map_err(|e| e.to_string())
    })?
}

fn remove_token(caller: &Caller, cg: &File) {
    let _ = as_user(caller, || unsafe { libc::unlinkat(cg.as_raw_fd(), c"token".as_ptr(), 0) });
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

/// Splits the login input: the username is trimmed, the password is verbatim.
fn parse_credentials(input: &str) -> Result<(String, String), String> {
    let mut lines = input.split('\n');
    let username = lines.next().unwrap_or("").trim().to_string();
    let password = lines.next().unwrap_or("").to_string();
    if username.is_empty() || username.len() > 128 || username.chars().any(char::is_control) {
        return Err("invalid username".into());
    }
    if password.is_empty() || password.len() > 256 || password.contains('\0') {
        return Err("invalid password".into());
    }
    Ok((username, password))
}

fn login(caller: &Caller) -> Result<i32, String> {
    caller.require_user()?;
    let mut input = String::new();
    io::stdin().take(4096).read_to_string(&mut input).map_err(|e| e.to_string())?;
    let (username, password) = parse_credentials(&input)?;

    let _lock = acquire_lock()?;
    let cg = open_cg_home(caller)?;
    let backup = read_config(caller, &cg)?;
    verify_cli()?;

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
    let setup = run_cli(caller, &["--setup".into()], Some(&answers), &env, SETUP_TIMEOUT, |l| {
        if !l.contains("[ENTER]") {
            relay(l);
        }
        push_capped(&mut transcript, l);
    });

    let mut verify = Vec::new();
    let mut error = setup.as_ref().err().cloned();
    if matches!(setup, Ok(0)) {
        emit("@@STEP Verifying your account");
        let vcode = run_cli(caller, &["--traffic".into(), "--country-code".into()], None, &[], VERIFY_TIMEOUT, |l| {
            push_capped(&mut verify, l);
        });
        if matches!(vcode, Ok(0)) && verify.iter().any(|l| l.contains("Country Code")) {
            emit("@@RESULT ok");
            return Ok(0);
        }
        error = vcode.err();
    }

    // Roll back so a wrong password does not stay in the configuration.
    match &backup {
        Some(data) => {
            let _ = write_config(caller, &cg, data, true);
        }
        None => {
            if let Ok(Some(data)) = read_config(caller, &cg) {
                let text = blank_password(&String::from_utf8_lossy(&data));
                let _ = write_config(caller, &cg, text.as_bytes(), false);
            }
        }
    }
    remove_token(caller, &cg);

    let all: Vec<String> = transcript.into_iter().chain(verify).collect();
    let low: Vec<String> = all.iter().map(|l| l.to_lowercase()).collect();
    let msg = if low.iter().any(|l| l.contains("wrong login credentials") || l.contains("authentication error")) {
        "Invalid username or password!".to_string()
    } else if let Some(e) = error {
        e
    } else {
        failure_message(&all)
    };
    emit(&format!("@@RESULT fail {}", clean_line(&msg)));
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().copied().map(String::from).collect()
    }

    #[test]
    fn pty_relays_lines_live() {
        let mut seen: Vec<String> = Vec::new();
        let code = run_on_pty(
            "/bin/sh",
            &s(&["-c", "printf 'Select server ... '; sleep 0.4; echo paris-s1-i01; read a; echo got:$a; printf 'a\\033[0mb\\tc\\r\\n'; exit 3"]),
            Some("y\n"),
            &[],
            Duration::from_secs(10),
            |l| seen.push(l.to_string()),
        )
        .unwrap();
        assert_eq!(code, 3);
        assert_eq!(seen[0], "Select server ... paris-s1-i01");
        assert_eq!(seen[1], "got:y");
        assert_eq!(seen[2], "a[0mb\tc");
    }

    #[test]
    fn pty_times_out_and_kills_the_group() {
        let start = Instant::now();
        let marker = std::env::temp_dir().join(format!("cgvpn-pty-timeout-{}", std::process::id()));
        let script = format!("(sleep 3; touch '{}') & echo started; sleep 30", marker.display());
        let mut seen = Vec::new();
        let res = run_on_pty("/bin/sh", &s(&["-c", &script]), None, &[], Duration::from_millis(600), |l| seen.push(l.to_string()));
        assert_eq!(res, Err(TIMEOUT_MSG.to_string()));
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(seen, vec!["started".to_string()]);
        std::thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "the background child of the CLI must be stopped too");

        // the CLI closes its output but keeps running
        let start = Instant::now();
        let res = run_on_pty("/bin/sh", &s(&["-c", "exec >/dev/null 2>&1; sleep 30"]), None, &[], Duration::from_millis(600), |_| {});
        assert_eq!(res, Err(TIMEOUT_MSG.to_string()));
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn pty_cuts_overlong_lines() {
        let mut lens = Vec::new();
        let code = run_on_pty(
            "/bin/sh",
            &s(&["-c", "head -c 150000 /dev/zero | tr '\\0' a; echo; echo end"]),
            None,
            &[],
            Duration::from_secs(10),
            |l| lens.push(l.len()),
        )
        .unwrap();
        assert_eq!(code, 0);
        assert!(lens.iter().all(|l| *l <= MAX_LINE + 4096));
        assert_eq!(lens.iter().sum::<usize>(), 150_000 + 3);
    }

    #[test]
    fn transcript_is_capped() {
        let mut t = Vec::new();
        for i in 0..1000 {
            push_capped(&mut t, &i.to_string());
        }
        assert_eq!(t.len(), MAX_TRANSCRIPT);
        assert_eq!(t.last().map(String::as_str), Some("999"));
    }

    #[test]
    fn relayed_lines_are_never_status_lines() {
        assert_eq!(relay_line("@@RESULT ok openvpn tun0"), " @@RESULT ok openvpn tun0");
        assert_eq!(relay_line("\u{1b}@@KILLSWITCH off"), " @@KILLSWITCH off");
        assert_eq!(relay_line("Connecting\r"), "Connecting");
        assert_eq!(relay_line("a\u{7}b\tc\u{0}"), "ab\tc");
        assert_eq!(relay_line(" @@x"), " @@x");
        assert_eq!(relay_line("plain"), "plain");
    }

    #[test]
    fn parses_openvpn_peer() {
        let log = "2026-12-30 01:49:33 us=66655 UDPv4 link remote: [AF_INET]198.51.100.23:443\n\
                   2026-12-30 01:49:33 us=82377 TLS: Initial packet from [AF_INET]198.51.100.23:443, sid=b5b68ec9\n\
                   2026-12-30 01:49:33 us=186349 [paris-rack463.nodes.gen4.ninja] Peer Connection Initiated with [AF_INET]198.51.100.23:443\n";
        assert_eq!(endpoints_from_openvpn_log(log), vec!["198.51.100.23".to_string()]);
        assert_eq!(endpoints_from_openvpn_log("nothing here"), [] as [std::string::String; 0]);
        let mapped = "UDPv6 link remote: [AF_INET6]::ffff:198.51.100.9:443\n";
        assert_eq!(endpoints_from_openvpn_log(mapped), vec!["198.51.100.9".to_string()]);
    }

    #[test]
    fn finds_openvpn_iface_in_log_and_fdinfo() {
        let log = "2026-12-30 x TUN/TAP device tun0 opened\n2026-12-30 y net_iface_mtu_set: mtu 1500 for tun0\n";
        assert_eq!(iface_from_openvpn_log(log).as_deref(), Some("tun0"));
        assert_eq!(iface_from_openvpn_log("2026 DCO device tun3 opened\n").as_deref(), Some("tun3"));
        assert_eq!(iface_from_openvpn_log("TUN/TAP device tun\"x opened\n"), None);
        assert_eq!(iface_from_fdinfo("pos:\t0\nflags:\t02004002\nmnt_id:\t26\nino:\t1061\niff:\ttun1\n").as_deref(), Some("tun1"));
        assert_eq!(iface_from_fdinfo("pos:\t0\n"), None);
    }

    #[test]
    fn normalises_addresses() {
        assert_eq!(normalize_ip("::ffff:203.0.113.5").as_deref(), Some("203.0.113.5"));
        assert_eq!(normalize_ip("2001:db8::1").as_deref(), Some("2001:db8::1"));
        assert_eq!(normalize_ip("203.0.113.5").as_deref(), Some("203.0.113.5"));
        assert_eq!(normalize_ip("0.0.0.0"), None);
        assert_eq!(normalize_ip("::"), None);
        assert_eq!(normalize_ip("127.0.0.1"), None);
        assert_eq!(normalize_ip("::ffff:127.0.0.1"), None);
        assert_eq!(normalize_ip("example.com"), None);
        assert_eq!(endpoint_host("[2001:db8::1]:51820"), Some("2001:db8::1"));
        assert_eq!(endpoint_host("203.0.113.5:51820"), Some("203.0.113.5"));
    }

    #[cfg(target_endian = "little")]
    #[test]
    fn parses_proc_net_sockets() {
        let udp = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n\
                   1234: 0F02000A:A3F1 176433C6:01BB 01 00000000:00000000 00:00000000 00000000     0        0 4242 2 0000000000000000 0\n\
                   1235: 00000000:0044 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 4243 2 0000000000000000 0\n\
                   1236: 0100007F:0035 0100007F:9C40 01 00000000:00000000 00:00000000 00000000     0        0 4244 2 0000000000000000 0\n\
                   1237: 0F02000A:A3F2 09090909:01BB 01 00000000:00000000 00:00000000 00000000     0        0 9999 2 0000000000000000 0\n";
        assert_eq!(remotes_from_proc_net(udp, &[4242, 4243, 4244]), vec!["198.51.100.23".to_string()]);
        let udp6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
                    0: 00000000000000000000000000000000:A3F1 0000000000000000FFFF0000176433C6:01BB 01 00000000:00000000 00:00000000 00000000     0        0 77 2 0\n\
                    1: 00000000000000000000000000000000:A3F2 B80D0120000000000000000001000000:01BB 01 00000000:00000000 00:00000000 00000000     0        0 78 2 0\n";
        assert_eq!(remotes_from_proc_net(udp6, &[77, 78]), vec!["198.51.100.23".to_string(), "2001:db8::1".to_string()]);
        assert_eq!(parse_proc_net_addr("176433C6:0000"), None);
        assert_eq!(parse_proc_net_addr("zz:01BB"), None);
    }

    #[test]
    fn matches_only_cyberghost_openvpn() {
        let cg = b"/usr/sbin/openvpn\0--config\0/usr/local/cyberghost/openvpn/openvpn.ovpn\0--cd\0/usr/local/cyberghost/openvpn\0--remote\0x\x00443\0--log\0/var/log/cyberghost/alice/1.log\0--daemon\0";
        assert!(is_cyberghost_openvpn_cmdline(cg));
        assert_eq!(cmdline_value(cg, "--log").as_deref(), Some("/var/log/cyberghost/alice/1.log"));
        assert!(!is_cyberghost_openvpn_cmdline(b"openvpn\0--config\0/etc/openvpn/client.conf\0"));
        assert!(!is_cyberghost_openvpn_cmdline(b"openvpn\0--cd\0/usr/local/cyberghost/openvpn-evil\0"));
        assert!(!is_cyberghost_openvpn_cmdline(b"openvpn\0--cd /usr/local/cyberghost/openvpn\0"));
        assert!(!is_cyberghost_openvpn_cmdline(b""));
        assert!(owned_by_system("Name:\topenvpn\nUid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\n"));
        assert!(owned_by_system("Uid:\t65534\t65534\t65534\t65534\n"));
        assert!(!owned_by_system("Uid:\t1000\t1000\t1000\t1000\n"));
        assert!(!owned_by_system("Uid:\t0\t1000\t0\t0\n"));
        assert!(!owned_by_system("Name:\topenvpn\n"));
        assert!(safe_log_path("/var/log/cyberghost/alice/1.log"));
        assert!(!safe_log_path("/var/log/cyberghost/../../etc/shadow"));
        assert!(!safe_log_path("/etc/shadow"));
    }

    #[test]
    fn parses_tunnel_records() {
        let t = parse_tunnel_file("wireguard cyberghost 0 51820\n").unwrap();
        assert_eq!((t.protocol.as_str(), t.iface.as_str(), t.pid, t.fwmark), ("wireguard", "cyberghost", 0, 51820));
        assert!(parse_tunnel_file("openvpn tun0 1234 0\n").is_some());
        assert!(parse_tunnel_file("openvpn tun\"0 1234 0\n").is_none());
        assert!(parse_tunnel_file("ikev2 tun0 1 0\n").is_none());
        assert!(parse_tunnel_file("openvpn tun0\n").is_none());
        assert_eq!(parse_fwmark("0xca6c\n"), Some(0xca6c));
        assert_eq!(parse_fwmark("51820"), Some(51820));
        assert_eq!(parse_fwmark("off\n"), None);
        assert_eq!(parse_fwmark("0x0"), None);
        assert_eq!(parse_ipv6_saved("default=1\nall=0\nother=1\nall=7\n"), vec![("all", "0"), ("default", "1")]);
    }

    #[test]
    fn recognises_cli_resolv_conf() {
        assert!(looks_like_cli_resolv_conf("nameserver 10.101.0.243\n"));
        assert!(!looks_like_cli_resolv_conf("# Generated by NetworkManager\nnameserver 192.168.1.1\n"));
        assert!(!looks_like_cli_resolv_conf(""));
    }

    static NFT_FILES: AtomicUsize = AtomicUsize::new(0);

    /// Checks a ruleset with `nft -c` in a throwaway user and network
    /// namespace, then loads it twice there (atomic replacement of an existing
    /// table). None when unshare or nft are not usable.
    fn nft_validate(rules: &str) -> Option<Result<(), String>> {
        let usable = Command::new("unshare")
            .args(["-rn", "nft", "list", "ruleset"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !usable {
            eprintln!("skipping nft validation: `unshare -rn nft` is not available");
            return None;
        }
        let n = NFT_FILES.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("cgvpn-nft-{}-{n}.nft", std::process::id()));
        fs::write(&path, rules).unwrap();
        let p = path.display().to_string();
        let check = Command::new("unshare").args(["-rn", "nft", "-c", "-f", &p]).output().unwrap();
        let load = Command::new("unshare")
            .args(["-rn", "sh", "-c", &format!("nft -f '{p}' && nft -f '{p}' && nft list ruleset >/dev/null")])
            .output()
            .unwrap();
        let _ = fs::remove_file(&path);
        for out in [check, load] {
            if !out.status.success() {
                return Some(Err(format!("{}\n{rules}", String::from_utf8_lossy(&out.stderr))));
            }
        }
        Some(Ok(()))
    }

    fn assert_valid(rules: &str) {
        if let Some(Err(e)) = nft_validate(rules) {
            panic!("invalid ruleset: {e}");
        }
    }

    fn output_chain(rules: &str) -> &str {
        let start = rules.find("chain output").unwrap();
        let end = rules[start..].find("  }\n").unwrap();
        &rules[start..start + end]
    }

    #[test]
    fn renders_every_killswitch_state() {
        let eps = vec!["198.51.100.7".to_string(), "2001:db8::1".to_string()];
        let none: Vec<String> = Vec::new();
        let states = [
            KsState::Connecting { tunnel: None, resolver_uids: &[102, 990] },
            KsState::Connecting { tunnel: Some("cyberghost"), resolver_uids: &[] },
            KsState::Connected { tunnel: "tun0", endpoints: &eps, fwmark: None },
            KsState::Connected { tunnel: "cyberghost", endpoints: &eps[..1], fwmark: Some(0xca6c) },
            KsState::Connected { tunnel: "cyberghost", endpoints: &none, fwmark: Some(51820) },
            KsState::Connected { tunnel: "tun0", endpoints: &none, fwmark: None },
            KsState::Blocked,
        ];
        for state in &states {
            for allow_lan in [false, true] {
                let rules = killswitch_rules(state, allow_lan);
                let out = output_chain(&rules);
                assert!(rules.starts_with("table inet cgvpn_killswitch\ndelete table inet cgvpn_killswitch\n"));
                assert!(out.contains("policy drop"));
                assert!(out.contains("oifname \"lo\" accept"));
                assert!(out.contains("udp sport 546 udp dport 547 accept"));
                assert!(out.contains("mld2-listener-report"));
                assert!(!rules.contains("tun*"));
                assert!(!rules.contains("100.64."));
                assert!(rules.contains("chain forward {\n    type filter hook forward priority -10; policy drop;"));
                assert_eq!(out.contains("jump lan"), allow_lan);
                assert_eq!(rules.contains("chain lan"), allow_lan);
                if allow_lan {
                    // tunnel and root accepts come before the LAN jump
                    let jump = out.find("jump lan").unwrap();
                    for accept in ["oifname \"tun0\"", "oifname \"cyberghost\"", "meta skuid 0", "daddr 198.51.100.7"] {
                        if let Some(pos) = out.find(accept) {
                            assert!(pos < jump, "{accept} after the LAN jump");
                        }
                    }
                    let lan = &rules[rules.find("chain lan").unwrap()..];
                    assert!(lan.find("th dport { 53, 853 } drop").unwrap() < lan.find("@private4 accept").unwrap());
                }
                assert_valid(&rules);
            }
        }

        let connecting = killswitch_rules(&states[0], false);
        assert!(output_chain(&connecting).contains("meta skuid 0 accept"));
        assert!(connecting.contains("meta skuid { 102, 990 } meta l4proto { tcp, udp } th dport { 53, 853 } accept"));

        let openvpn = killswitch_rules(&states[2], false);
        assert!(openvpn.contains("oifname \"tun0\" accept"));
        assert!(openvpn.contains("ip daddr 198.51.100.7 accept"));
        assert!(openvpn.contains("ip6 daddr 2001:db8::1 accept"));
        assert!(!openvpn.contains("skuid"));
        assert!(openvpn.contains("iifname \"tun0\" ct state established,related accept"));
        assert_eq!(states[2].detail(), "198.51.100.7,2001:db8::1");

        let wg = killswitch_rules(&states[3], false);
        assert!(wg.contains("meta mark 0xca6c accept"));
        assert!(!wg.contains("skuid"));
        assert_eq!(states[4].detail(), "fwmark");
        assert!(!states[4].reduced());

        let reduced = killswitch_rules(&states[5], false);
        assert!(states[5].reduced());
        assert_eq!(states[5].detail(), "reduced");
        assert!(output_chain(&reduced).contains("meta skuid 0 accept"));

        let blocked = killswitch_rules(&KsState::Blocked, false);
        let out = output_chain(&blocked);
        assert!(!out.contains("skuid") && !out.contains("daddr") && !out.contains("oifname \"tun"));
        assert_eq!(KsState::Blocked.detail(), "blocked");

        // defensive: odd names or addresses never reach the ruleset
        let bad = vec!["1.2.3.4; flush ruleset".to_string()];
        let rules = killswitch_rules(&KsState::Connected { tunnel: "tun0\"", endpoints: &bad, fwmark: None }, false);
        assert!(!rules.contains("flush") && !rules.contains("tun0\""));
    }

    #[test]
    fn renders_ipv6_guard() {
        for (tunnel, allow_lan) in [("tun0", false), ("cyberghost", true)] {
            let rules = v6guard_rules(tunnel, allow_lan);
            assert!(rules.starts_with("table inet cgvpn_v6guard\ndelete table inet cgvpn_v6guard\n"));
            assert!(rules.contains("reject with icmpv6 type admin-prohibited"));
            assert!(rules.contains(&format!("oifname {{ \"lo\", \"{tunnel}\" }} accept")));
            assert_eq!(rules.contains("elements = { fe80::/10, ff00::/8, fc00::/7 }"), allow_lan);
            assert_valid(&rules);
            assert_valid(&format!("{}{rules}", killswitch_rules(&KsState::Blocked, allow_lan)));
        }
        assert_valid(&format!("table inet {KS_TABLE}\ndelete table inet {KS_TABLE}\n"));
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
        assert!(parse_connect(&s(&["--country", "FR", "--transport", "icmp"])).is_err());
        assert!(parse_connect(&s(&["--country", "FR", "--killswitch", "--bogus"])).is_err());
        assert!(parse_connect(&s(&["--country"])).is_err());
        assert!(parse_connect(&s(&["--country", "FR", "--city", "Paris", "--server", "paris s1"])).is_err());
        assert!(valid_city("Saint-Étienne"));
        assert!(valid_city("Singapore-2"));
        assert!(valid_service("L`Equipe FR"));
        assert!(!valid_city("Paris\nx"));
        assert!(!valid_service("--connect"));
        assert!(valid_service("Disney Plus US"));
        assert!(valid_service("HBO Max CH"));
        assert!(valid_iface("cyberghost") && valid_iface("tun0") && valid_iface("eth0.10"));
        assert!(!valid_iface("tun\"0") && !valid_iface("") && !valid_iface("a-very-long-interface"));
    }

    #[test]
    fn credentials_keep_the_password_verbatim() {
        let (u, p) = parse_credentials(" alice@example.com \r\npass word\r\n").unwrap();
        assert_eq!(u, "alice@example.com");
        assert_eq!(p, "pass word\r");
        assert!(parse_credentials("alice\n\n").is_err());
        assert!(parse_credentials("\npw\n").is_err());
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
