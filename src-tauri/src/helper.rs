//! Runs the privileged helper through pkexec and parses its status lines.

use crate::paths;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone, Default)]
pub struct HelperOutcome {
    pub ok: bool,
    pub message: Option<String>,
    /// Extra words after "@@RESULT ok" (e.g. protocol and interface).
    pub fields: Vec<String>,
    pub server: Option<String>,
    pub killswitch: Option<bool>,
    pub warnings: Vec<String>,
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

/// Runs `pkexec <program> <args>`, reporting progress through `on_event`.
pub async fn run_privileged(
    program: &str,
    args: &[String],
    stdin_data: Option<String>,
    mut on_event: impl FnMut(HelperEvent) + Send,
) -> Result<HelperOutcome, String> {
    // CGVPN_PKEXEC lets tests substitute a launcher (it only affects this process).
    let pkexec = std::env::var_os("CGVPN_PKEXEC")
        .map(std::path::PathBuf::from)
        .or_else(|| paths::which("pkexec"))
        .ok_or("pkexec (polkit) is not installed.")?;
    let mut child = tokio::process::Command::new(pkexec)
        .arg(program)
        .args(args)
        .stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot start pkexec: {e}"))?;

    if let (Some(data), Some(mut stdin)) = (stdin_data, child.stdin.take()) {
        stdin.write_all(data.as_bytes()).await.map_err(|e| e.to_string())?;
        drop(stdin);
    }

    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let err_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        let mut collected = Vec::new();
        while let Ok(Some(line)) = lines.next_line().await {
            collected.push(line);
        }
        collected
    });

    let mut outcome = HelperOutcome::default();
    let mut got_result = false;
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim_end_matches('\r').to_string();
        if let Some(rest) = line.strip_prefix("@@") {
            let (tag, value) = rest.split_once(' ').unwrap_or((rest, ""));
            match tag {
                "STEP" => on_event(HelperEvent::Step(value.to_string())),
                "SERVER" => {
                    outcome.server = Some(value.to_string());
                    on_event(HelperEvent::Server(value.to_string()));
                }
                "KILLSWITCH" => outcome.killswitch = Some(value.starts_with("on")),
                "WARN" => outcome.warnings.push(value.to_string()),
                "RESULT" => {
                    got_result = true;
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
        } else {
            if !line.trim().is_empty() {
                on_event(HelperEvent::Line(line.clone()));
            }
            outcome.log.push(line);
        }
    }

    let status = child.wait().await.map_err(|e| e.to_string())?;
    let stderr_lines = err_task.await.unwrap_or_default();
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
        return Err("The CyberGhost system components are not installed. Open Settings → Help to run the system setup.".into());
    }
    run_privileged(paths::HELPER_PATH, args, stdin_data, on_event).await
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
             echo \"@@SERVER paris-s404-i03\"\necho \"@@KILLSWITCH on 198.51.100.7\"\necho \"@@WARN careful\"\n\
             echo \"stdin=$user\"\nif [ \"$1\" = ok ]; then echo \"@@RESULT ok wireguard cyberghost\"; else echo \"@@RESULT fail Boom happened\"; fi\n",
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
        let dir = std::env::temp_dir().join(format!("cgvpn-helper-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CGVPN_PKEXEC", fake_launcher(&dir));
        let helper = dir.join("fake-helper").to_string_lossy().to_string();
        let rt = tokio::runtime::Runtime::new().unwrap();

        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let ok = rt
            .block_on(run_privileged(&helper, &["ok".into()], Some("me\n".into()), move |e| ev.lock().unwrap().push(format!("{e:?}"))))
            .unwrap();
        assert!(ok.ok);
        assert_eq!(ok.fields, vec!["wireguard", "cyberghost"]);
        assert_eq!(ok.server.as_deref(), Some("paris-s404-i03"));
        assert_eq!(ok.killswitch, Some(true));
        assert_eq!(ok.warnings, vec!["careful"]);
        assert!(ok.log.iter().any(|l| l == "stdin=me"));
        let ev = events.lock().unwrap();
        assert!(ev.iter().any(|e| e.contains("Step(\"Preparing connection\")")));
        assert!(ev.iter().any(|e| e.contains("Line(\"Select server ... paris-s404-i03\")")));

        let fail = rt.block_on(run_privileged(&helper, &["fail".into()], Some("x\n".into()), |_| {})).unwrap();
        assert!(!fail.ok);
        assert_eq!(fail.message.as_deref(), Some("Boom happened"));

        let missing = rt.block_on(run_privileged("/bin/false", &[], None, |_| {})).unwrap();
        assert!(!missing.ok && missing.message.is_some());
        std::env::remove_var("CGVPN_PKEXEC");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn friendly_steps() {
        assert_eq!(friendly_step("Select server ... x").as_deref(), Some("Selecting the best server"));
        assert_eq!(friendly_step("random"), None);
    }
}
