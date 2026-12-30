//! Finds the active CyberGhost tunnel: the WireGuard interface, or the
//! interface of the OpenVPN process started by the CyberGhost CLI.

use crate::paths;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const CG_OPENVPN_DIR: &str = "/usr/local/cyberghost/openvpn";
const LOG_ROOT: &str = "/var/log/cyberghost/";
pub const LOG_WINDOW: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tunnel {
    pub protocol: String,
    pub iface: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenVpnProcess {
    pub pid: u32,
    pub log: Option<PathBuf>,
}

/// Contents of /run/cyberghost-vpn-gui/tunnel, written by the helper:
/// `<protocol> <iface> <openvpn-pid-or-0> <wg-fwmark-or-0>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelRecord {
    pub protocol: String,
    pub iface: String,
    pub pid: u32,
}

pub fn valid_iface(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name != "."
        && name != ".."
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b))
}

pub fn is_numbered_tun(name: &str) -> bool {
    name.strip_prefix("tun").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn args(cmdline: &[u8]) -> Vec<&[u8]> {
    cmdline.strip_suffix(&[0]).unwrap_or(cmdline).split(|b| *b == 0).collect()
}

/// The CLI starts OpenVPN with `--cd /usr/local/cyberghost/openvpn`.
pub fn is_cyberghost_openvpn(cmdline: &[u8]) -> bool {
    let dir = CG_OPENVPN_DIR.as_bytes();
    args(cmdline).windows(2).any(|w| {
        let value = w[1].strip_suffix(b"/").unwrap_or(w[1]);
        w[0] == b"--cd" && value == dir
    })
}

/// The `--log` file of a CyberGhost OpenVPN command line (under /var/log/cyberghost).
pub fn log_path(cmdline: &[u8]) -> Option<PathBuf> {
    let list = args(cmdline);
    let value = list.windows(2).find(|w| w[0] == b"--log" || w[0] == b"--log-append").map(|w| w[1])?;
    let path = std::str::from_utf8(value).ok()?;
    (path.starts_with(LOG_ROOT) && !path.contains("/../") && path.ends_with(".log")).then(|| PathBuf::from(path))
}

/// The device named in the last "TUN/TAP device X opened" / "DCO device X opened" line.
pub fn parse_log_iface(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        ["TUN/TAP device ", "DCO device "].iter().find_map(|marker| {
            let rest = &line[line.find(marker)? + marker.len()..];
            let name = rest.strip_suffix(" opened").or_else(|| rest.split_once(" opened").map(|(n, _)| n))?;
            valid_iface(name.trim()).then(|| name.trim().to_string())
        })
    })
}

pub fn parse_tunnel_record(text: &str) -> Option<TunnelRecord> {
    let mut words = text.split_whitespace();
    let protocol = words.next()?;
    let iface = words.next()?;
    let pid = words.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    if !matches!(protocol, "openvpn" | "wireguard") || !valid_iface(iface) {
        return None;
    }
    Some(TunnelRecord { protocol: protocol.into(), iface: iface.into(), pid })
}

/// True when the routing tables (/proc/net/route, /proc/net/ipv6_route) have
/// a usable default route.
pub fn parse_default_route(v4: &str, v6: &str) -> bool {
    let v4_default = v4.lines().skip(1).any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() >= 8
            && f[0] != "lo"
            && f[1] == "00000000"
            && f[7] == "00000000"
            && u32::from_str_radix(f[3], 16).is_ok_and(|flags| flags & 0x1 != 0)
    });
    let v6_default = v6.lines().any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() >= 10
            && f[9] != "lo"
            && f[0].bytes().all(|b| b == b'0')
            && f[1] == "00"
            && u32::from_str_radix(f[8], 16).is_ok_and(|flags| flags & 0x1 != 0 && flags & 0x200 == 0)
    });
    v4_default || v6_default
}

pub fn has_default_route() -> bool {
    let v4 = fs::read_to_string("/proc/net/route").unwrap_or_default();
    let v6 = fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    parse_default_route(&v4, &v6)
}

fn iface_exists(name: &str) -> bool {
    valid_iface(name) && Path::new("/sys/class/net").join(name).exists()
}

pub fn ifindex(iface: &str) -> Option<u32> {
    if !valid_iface(iface) {
        return None;
    }
    fs::read_to_string(format!("/sys/class/net/{iface}/ifindex")).ok()?.trim().parse().ok()
}

/// The OpenVPN process started by the CyberGhost CLI, if any.
pub fn cyberghost_openvpn() -> Option<OpenVpnProcess> {
    let entries = fs::read_dir("/proc").ok()?;
    entries.flatten().find_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let comm = fs::read_to_string(e.path().join("comm")).ok()?;
        if comm.trim() != "openvpn" {
            return None;
        }
        let cmdline = fs::read(e.path().join("cmdline")).ok()?;
        is_cyberghost_openvpn(&cmdline).then(|| OpenVpnProcess { pid, log: log_path(&cmdline) })
    })
}

/// Last `max` bytes of a file, starting at a line boundary.
pub fn read_tail(path: &Path, max: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(max);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(max).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        return Some(text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default());
    }
    Some(text)
}

pub fn read_head(path: &Path, max: u64) -> Option<String> {
    let mut buf = Vec::new();
    File::open(path).ok()?.take(max).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn fallback_iface() -> Option<String> {
    let mut list: Vec<(u64, String)> = fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            is_numbered_tun(&name).then(|| (name[3..].parse().unwrap_or(u64::MAX), name))
        })
        .collect();
    list.sort();
    list.into_iter().next().map(|(_, n)| n)
}

fn openvpn_iface(proc: &OpenVpnProcess) -> Option<String> {
    static KNOWN: Mutex<Option<(u32, String)>> = Mutex::new(None);
    if let Some((pid, iface)) = KNOWN.lock().unwrap().clone() {
        if pid == proc.pid && iface_exists(&iface) {
            return Some(iface);
        }
    }
    let from_record = fs::read_to_string(paths::TUNNEL_FILE)
        .ok()
        .and_then(|t| parse_tunnel_record(&t))
        .filter(|r| r.protocol == "openvpn" && r.pid == proc.pid && iface_exists(&r.iface))
        .map(|r| r.iface);
    let found = from_record.or_else(|| {
        let log = read_tail(proc.log.as_ref()?, LOG_WINDOW)?;
        parse_log_iface(&log).filter(|i| iface_exists(i))
    });
    if let Some(iface) = &found {
        *KNOWN.lock().unwrap() = Some((proc.pid, iface.clone()));
        return found;
    }
    fallback_iface()
}

/// The active CyberGhost tunnel. Other VPNs (Tailscale, WARP, ZeroTier,
/// other OpenVPN instances) are ignored.
pub fn detect() -> Option<Tunnel> {
    if iface_exists(paths::WG_IFACE) {
        return Some(Tunnel { protocol: "wireguard".into(), iface: paths::WG_IFACE.into() });
    }
    let proc = cyberghost_openvpn()?;
    openvpn_iface(&proc).map(|iface| Tunnel { protocol: "openvpn".into(), iface })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmdline(args: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for a in args {
            v.extend_from_slice(a.as_bytes());
            v.push(0);
        }
        v
    }

    #[test]
    fn identifies_the_cyberghost_openvpn() {
        let cg = cmdline(&[
            "openvpn", "--daemon", "--cd", "/usr/local/cyberghost/openvpn/", "--config", "openvpn.ovpn", "--log",
            "/var/log/cyberghost/me/1700000000.log",
        ]);
        assert!(is_cyberghost_openvpn(&cg));
        assert_eq!(log_path(&cg), Some(PathBuf::from("/var/log/cyberghost/me/1700000000.log")));

        let other = cmdline(&["openvpn", "--config", "/etc/openvpn/client/work.conf", "--log", "/tmp/x.log"]);
        assert!(!is_cyberghost_openvpn(&other));
        assert_eq!(log_path(&other), None);
        assert!(!is_cyberghost_openvpn(&cmdline(&["openvpn", "--cd", "/usr/local/cyberghost/openvpnx"])));
        assert!(!is_cyberghost_openvpn(&cmdline(&["openvpn", "/usr/local/cyberghost/openvpn", "--cd"])));
        assert_eq!(log_path(&cmdline(&["openvpn", "--log", "/var/log/cyberghost/../../etc/shadow.log"])), None);
    }

    #[test]
    fn parses_log_and_record() {
        let log = "2024-01-01 10:00:00 TUN/TAP device tun0 opened\n2024-01-01 10:05:00 DCO device tun3 opened\nInitialization Sequence Completed\n";
        assert_eq!(parse_log_iface(log).as_deref(), Some("tun3"));
        assert_eq!(parse_log_iface("Sat Jan 1 TUN/TAP device tun1 opened").as_deref(), Some("tun1"));
        assert_eq!(parse_log_iface("TUN/TAP device ../x opened"), None);
        assert_eq!(parse_log_iface("nothing here"), None);

        assert_eq!(
            parse_tunnel_record("openvpn tun2 4242 0\n"),
            Some(TunnelRecord { protocol: "openvpn".into(), iface: "tun2".into(), pid: 4242 })
        );
        assert_eq!(parse_tunnel_record("wireguard cyberghost 0 51820").map(|r| r.pid), Some(0));
        assert_eq!(parse_tunnel_record("ipsec x 1 0"), None);
        assert_eq!(parse_tunnel_record(""), None);
        assert!(is_numbered_tun("tun10") && !is_numbered_tun("tun") && !is_numbered_tun("tailscale0"));
    }

    #[test]
    fn finds_default_routes() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  wlan0\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                  wlan0\t0002A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
        assert!(parse_default_route(v4, ""));
        let no_default = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
                          wlan0\t0002A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\n";
        let v6_lo = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200       lo\n";
        assert!(!parse_default_route(no_default, v6_lo));
        let v6 = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003    wlan0\n";
        assert!(parse_default_route(no_default, v6));
    }

    #[test]
    fn reads_file_windows() {
        let path = std::env::temp_dir().join(format!("cgvpn-tail-test-{}.log", std::process::id()));
        fs::write(&path, "first line\nsecond line\nthird\n").unwrap();
        assert_eq!(read_tail(&path, 13).as_deref(), Some("third\n"));
        assert_eq!(read_tail(&path, 1000).as_deref(), Some("first line\nsecond line\nthird\n"));
        assert_eq!(read_head(&path, 5).as_deref(), Some("first"));
        let _ = fs::remove_file(&path);
    }
}
