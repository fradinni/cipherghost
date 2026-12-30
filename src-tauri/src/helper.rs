//! Runs the privileged helper through pkexec and parses its status lines.

use crate::paths;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(180);
pub const SETUP_TIMEOUT: Duration = Duration::from_secs(30 * 60);
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Default)]
pub struct HelperOutcome {
    pub ok: bool,
    pub message: Option<String>,
    /// Extra words after "@@RESULT ok" (e.g. protocol and interface).
    pub fields: Vec<String>,
    pub server: Option<String>,
    pub killswitch: Option<bool>,
    pub warnings: Vec<String>,
    /// The helper reported `@@CANCELLED` (a disconnect cancelled this connect).
    pub cancelled: bool,
    pub log: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum HelperEvent {
    Step(String),
    Server(String),
    Line(String),
}

pub fn helper_available() -> bool {
    paths::is_executable(std::path::Path::new(paths::HELPER_PATH))
}

fn pkexec_path() -> Option<std::path::PathBuf> {
    // CIPHERGHOST_PKEXEC lets tests substitute a launcher; release builds ignore it.
    if cfg!(any(debug_assertions, test)) {
        if let Some(p) = std::env::var_os("CIPHERGHOST_PKEXEC") {
            return Some(p.into());
        }
    }
    paths::system_binary(&["/usr/bin/pkexec", "/bin/pkexec"])
}

/// Applies one stdout line of the helper to `outcome`; returns the event to report.
pub fn parse_line(outcome: &mut HelperOutcome, got_result: &mut bool, line: &str) -> Option<HelperEvent> {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some(rest) = line.strip_prefix("@@") else {
        outcome.log.push(line.to_string());
        return (!line.trim().is_empty()).then(|| HelperEvent::Line(line.to_string()));
    };
    let (tag, value) = rest.split_once(' ').unwrap_or((rest, ""));
    match tag {
        "STEP" => return Some(HelperEvent::Step(value.to_string())),
        "SERVER" => {
            outcome.server = Some(value.to_string());
            return Some(HelperEvent::Server(value.to_string()));
        }
        "KILLSWITCH" => match value.split_whitespace().next().unwrap_or("") {
            "on" | "blocked" => outcome.killswitch = Some(true),
            "off" => outcome.killswitch = Some(false),
            _ => {}
        },
        "WARN" => outcome.warnings.push(value.to_string()),
        "CANCELLED" => outcome.cancelled = true,
        "RESULT" => {
            *got_result = true;
            let (status, msg) = value.split_once(' ').unwrap_or((value, ""));
            outcome.ok = status == "ok";
            if outcome.ok {
                outcome.fields = msg.split_whitespace().map(String::from).collect();
            } else if !msg.is_empty() {
                outcome.message = Some(msg.to_string());
            }
        }
        _ => {}
    }
    None
}

/// Reads lines until EOF; invalid UTF-8 is replaced instead of stopping the
/// read, so the child never blocks on a full pipe.
async fn for_each_line(reader: impl AsyncRead + Unpin, mut f: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) => break,
            Ok(_) => f(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

/// Runs `pkexec <program> <args>`, reporting progress through `on_event`.
pub async fn run_privileged(
    program: &str,
    args: &[String],
    stdin_data: Option<String>,
    timeout: Duration,
    mut on_event: impl FnMut(HelperEvent) + Send,
) -> Result<HelperOutcome, String> {
    let pkexec = pkexec_path().ok_or("pkexec (polkit) is not installed.")?;
    let mut child = tokio::process::Command::new(pkexec)
        .arg(program)
        .args(args)
        .stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start pkexec: {e}"))?;

    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let stdin = child.stdin.take();
    let mut err_task = tokio::spawn(async move {
        let mut collected = Vec::new();
        for_each_line(stderr, |l| collected.push(l)).await;
        collected
    });

    let work = async {
        if let (Some(data), Some(mut stdin)) = (stdin_data, stdin) {
            // A helper that exits early closes its stdin: its result explains why.
            let _ = stdin.write_all(data.as_bytes()).await;
            drop(stdin);
        }
        let mut outcome = HelperOutcome::default();
        let mut got_result = false;
        for_each_line(stdout, |line| {
            if let Some(ev) = parse_line(&mut outcome, &mut got_result, &line) {
                on_event(ev);
            }
        })
        .await;
        let status = child.wait().await.map_err(|e| e.to_string())?;
        Ok::<_, String>((outcome, got_result, status))
    };
    let (mut outcome, got_result, status) = match tokio::time::timeout(timeout, work).await {
        Ok(r) => r?,
        Err(_) => {
            err_task.abort();
            return Err("The privileged helper did not finish in time.".into());
        }
    };
    // A daemon started by the helper could keep stderr open: don't wait for it.
    let stderr_lines = match tokio::time::timeout(Duration::from_secs(2), &mut err_task).await {
        Ok(lines) => lines.unwrap_or_default(),
        Err(_) => {
            err_task.abort();
            Vec::new()
        }
    };
    outcome.log.extend(stderr_lines.iter().cloned());

    if !got_result {
        outcome.ok = false;
        outcome.message = Some(match status.code() {
            Some(126) => "Authorization was cancelled.".to_string(),
            Some(127) => "You are not authorized to change the VPN connection (polkit denied the request).".to_string(),
            _ => stderr_lines
                .iter()
                .rev()
                .find(|l| !l.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("The helper stopped unexpectedly ({status}).")),
        });
    }
    Ok(outcome)
}

pub async fn run_helper(
    args: &[String],
    stdin_data: Option<String>,
    on_event: impl FnMut(HelperEvent) + Send,
) -> Result<HelperOutcome, String> {
    if !helper_available() {
        return Err("The system components are not installed. Open Settings → Help to run the system setup.".into());
    }
    let timeout = if args.first().map(String::as_str) == Some("connect") { CONNECT_TIMEOUT } else { DEFAULT_TIMEOUT };
    run_privileged(paths::HELPER_PATH, args, stdin_data, timeout, on_event).await
}

/// Turns raw CLI progress lines into short UI messages.
pub fn friendly_step(line: &str) -> Option<String> {
    let l = line.trim();
    let map: &[(&str, &str)] = &[
        ("Perform authentication", "Authenticating"),
        ("Prepare OpenVPN connection", "Preparing OpenVPN connection"),
        ("Prepare Wireguard connection", "Preparing WireGuard connection"),
        ("Select server", "Selecting the best server"),
        ("Downloading configuration", "Downloading configuration"),
        ("Installing configuration", "Installing configuration"),
        ("Connecting", "Connecting"),
        ("Creating a new device", "Registering this device"),
        ("Setup account", "Setting up your account"),
    ];
    map.iter().find(|(k, _)| l.starts_with(k)).map(|(_, v)| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn fake_launcher(dir: &std::path::Path) -> std::path::PathBuf {
        let launcher = dir.join("fake-pkexec");
        std::fs::write(&launcher, "#!/bin/sh\nexec \"$@\"\n").unwrap();
        let helper = dir.join("fake-helper");
        std::fs::write(
            &helper,
            "#!/bin/sh\nread user\necho \"@@STEP Preparing connection\"\necho \"Select server ... paris-s404-i03\"\n\
             printf 'bad \\377\\376 bytes\\n'\nprintf 'err \\377\\n' >&2\n\
             echo \"@@SERVER paris-s404-i03\"\necho \"@@KILLSWITCH on 198.51.100.7\"\necho \"@@WARN careful\"\n\
             echo \"stdin=$user\"\nif [ \"$1\" = ok ]; then echo \"@@RESULT ok wireguard cyberghost\"; \
             elif [ \"$1\" = slow ]; then sleep 5; else echo \"@@RESULT fail Boom happened\"; fi\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        for f in [&launcher, &helper] {
            std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        launcher
    }

    #[test]
    fn parses_helper_protocol() {
        let dir = std::env::temp_dir().join(format!("cipherghost-helper-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CIPHERGHOST_PKEXEC", fake_launcher(&dir));
        let helper = dir.join("fake-helper").to_string_lossy().to_string();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let t = Duration::from_secs(20);

        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let ok = rt
            .block_on(run_privileged(&helper, &["ok".into()], Some("me\n".into()), t, move |e| ev.lock().unwrap().push(format!("{e:?}"))))
            .unwrap();
        assert!(ok.ok);
        assert_eq!(ok.fields, vec!["wireguard", "cyberghost"]);
        assert_eq!(ok.server.as_deref(), Some("paris-s404-i03"));
        assert_eq!(ok.killswitch, Some(true));
        assert_eq!(ok.warnings, vec!["careful"]);
        assert!(ok.log.iter().any(|l| l == "stdin=me"));
        assert!(ok.log.iter().any(|l| l.starts_with("bad ") && l.contains('\u{FFFD}')));
        assert!(ok.log.iter().any(|l| l.starts_with("err ")));
        let ev = events.lock().unwrap();
        assert!(ev.iter().any(|e| e.contains("Step(\"Preparing connection\")")));
        assert!(ev.iter().any(|e| e.contains("Line(\"Select server ... paris-s404-i03\")")));

        let fail = rt.block_on(run_privileged(&helper, &["fail".into()], Some("x\n".into()), t, |_| {})).unwrap();
        assert!(!fail.ok);
        assert_eq!(fail.message.as_deref(), Some("Boom happened"));

        let slow = rt.block_on(run_privileged(&helper, &["slow".into()], Some("x\n".into()), Duration::from_millis(500), |_| {}));
        assert!(slow.is_err());

        let missing = rt.block_on(run_privileged("/bin/false", &[], None, t, |_| {})).unwrap();
        assert!(!missing.ok && missing.message.is_some());
        std::env::remove_var("CIPHERGHOST_PKEXEC");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_status_lines() {
        let mut o = HelperOutcome::default();
        let mut got = false;
        for line in ["@@KILLSWITCH connecting", "@@CANCELLED", "@@RESULT fail Connection cancelled.\r\n"] {
            assert!(parse_line(&mut o, &mut got, line).is_none());
        }
        assert!(o.cancelled && got && !o.ok);
        assert_eq!(o.killswitch, None);
        assert_eq!(o.message.as_deref(), Some("Connection cancelled."));
        parse_line(&mut o, &mut got, "@@KILLSWITCH blocked");
        assert_eq!(o.killswitch, Some(true));
        parse_line(&mut o, &mut got, "@@KILLSWITCH off");
        assert_eq!(o.killswitch, Some(false));
        assert!(parse_line(&mut o, &mut got, "   ").is_none());
        assert!(matches!(parse_line(&mut o, &mut got, "plain"), Some(HelperEvent::Line(l)) if l == "plain"));
    }

    #[test]
    fn friendly_steps() {
        assert_eq!(friendly_step("Select server ... x").as_deref(), Some("Selecting the best server"));
        assert_eq!(friendly_step("random"), None);
    }
}
