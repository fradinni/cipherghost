//! Unprivileged calls to the CyberGhost CLI (server lists) and output parsing.

use crate::models::{City, Country, Server, StreamingService};
use crate::paths;
use crate::settings;
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const LIST_TTL: Duration = Duration::from_secs(15 * 60);
const LOAD_TTL: Duration = Duration::from_secs(3 * 60);
const CLI_TIMEOUT: Duration = Duration::from_secs(30);

pub struct CliClient {
    /// The CLI refreshes its token file on every call; run one at a time.
    lock: Mutex<()>,
    cache: std::sync::Mutex<HashMap<String, (Instant, serde_json::Value)>>,
}

/// One row of a PrettyTable, keyed by the header text.
pub type Row = HashMap<String, String>;

/// Parses the ASCII tables printed by the CLI:
///
/// ```text
/// +-----+------------+----------+------+
/// | No. |    City    | Instance | Load |
/// +-----+------------+----------+------+
/// |  1  | Marseille  |    52    | 30%  |
/// +-----+------------+----------+------+
/// ```
pub fn parse_table(text: &str) -> Option<Vec<Row>> {
    let mut header: Option<Vec<String>> = None;
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<String> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        match &header {
            None => header = Some(cells),
            Some(h) => {
                if cells.len() != h.len() {
                    continue;
                }
                rows.push(h.iter().cloned().zip(cells).collect());
            }
        }
    }
    header.map(|_| rows)
}

fn first_col<'a>(row: &'a Row, names: &[&str]) -> Option<&'a String> {
    names.iter().find_map(|n| row.get(*n))
}

fn percent(v: Option<&String>) -> u32 {
    v.and_then(|s| s.trim_end_matches('%').trim().parse::<f64>().ok()).map(|f| f.round() as u32).unwrap_or(0)
}

/// Extracts a readable error message from CLI output that has no table.
fn error_message(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return "The CyberGhost CLI returned no data.".into();
    }
    let joined = lines.join(" ");
    let low = joined.to_lowercase();
    if low.contains("config file") && low.contains("does not exist") {
        return "You are not logged in. Please log in to your CyberGhost account.".into();
    }
    if low.contains("http 204") {
        return "No servers are available for this selection.".into();
    }
    if low.contains("wrong login credentials") || low.contains("authentication error") {
        return "Your CyberGhost login is no longer valid. Please log in again.".into();
    }
    joined.chars().take(400).collect()
}

impl CliClient {
    pub fn new() -> Self {
        CliClient { lock: Mutex::new(()), cache: std::sync::Mutex::new(HashMap::new()) }
    }

    pub fn clear_cache(&self) {
        self.cache.lock().unwrap().clear();
    }

    fn cached<T: DeserializeOwned>(&self, key: &str, ttl: Duration) -> Option<T> {
        let cache = self.cache.lock().unwrap();
        let (at, value) = cache.get(key)?;
        if at.elapsed() > ttl {
            return None;
        }
        serde_json::from_value(value.clone()).ok()
    }

    fn store<T: Serialize>(&self, key: &str, value: &T) {
        if let Ok(v) = serde_json::to_value(value) {
            self.cache.lock().unwrap().insert(key.to_string(), (Instant::now(), v));
        }
    }

    async fn run(&self, args: &[String]) -> Result<String, String> {
        let bin = paths::cli_binary().ok_or("The CyberGhost CLI is not installed.")?;
        // The CLI is a PyInstaller onefile binary: the real program is a child
        // of the launcher, so it runs in its own process group.
        let child = tokio::process::Command::new(bin)
            .args(args)
            .env("LANG", "C.UTF-8")
            .env_remove("SUDO_USER")
            .current_dir(paths::home_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Cannot start the CyberGhost CLI: {e}"))?;
        let pgid = child.id();
        let out = match tokio::time::timeout(CLI_TIMEOUT, child.wait_with_output()).await {
            Ok(r) => r.map_err(|e| e.to_string())?,
            Err(_) => {
                if let Some(pgid) = pgid {
                    unsafe { libc::killpg(pgid as libc::pid_t, libc::SIGKILL) };
                }
                return Err("The CyberGhost CLI did not answer in time.".to_string());
            }
        };
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.trim().is_empty() {
            text.push('\n');
            text.push_str(&err);
        }
        Ok(text)
    }

    /// Runs one listing command, at most once at a time and once per cache
    /// period: concurrent identical requests share the first result.
    async fn fetch<T: Serialize + DeserializeOwned>(
        &self,
        key: &str,
        ttl: Duration,
        args: Vec<String>,
        parse: impl FnOnce(Vec<Row>) -> T,
    ) -> Result<T, String> {
        if let Some(v) = self.cached(key, ttl) {
            return Ok(v);
        }
        let _guard = self.lock.lock().await;
        if let Some(v) = self.cached(key, ttl) {
            return Ok(v);
        }
        let output = self.run(&args).await?;
        let rows = parse_table(&output).ok_or_else(|| error_message(&output))?;
        let value = parse(rows);
        self.store(key, &value);
        Ok(value)
    }

    fn base_args(protocol: &str, server_type: &str, service: Option<&str>) -> Vec<String> {
        let mut args = vec![format!("--{protocol}")];
        match server_type {
            "torrent" => args.push("--torrent".into()),
            "streaming" => {
                args.push("--streaming".into());
                if let Some(s) = service {
                    args.push(s.to_string());
                }
            }
            _ => args.push("--traffic".into()),
        }
        args
    }

    /// Countries; the last list is kept on disk for when the CLI cannot reach
    /// the API (e.g. while the kill switch blocks the user's traffic).
    pub async fn countries(&self, protocol: &str, server_type: &str) -> Result<Vec<Country>, String> {
        let server_type = if server_type == "torrent" { "torrent" } else { "traffic" };
        let protocol = if protocol == "openvpn" { "openvpn" } else { "wireguard" };
        let key = format!("countries:{protocol}:{server_type}");
        let file = format!("countries-{protocol}-{server_type}.json");
        let mut args = Self::base_args(protocol, server_type, None);
        args.push("--country-code".into());
        let fresh = self.cached::<Vec<Country>>(&key, LIST_TTL).is_none();
        let result = self
            .fetch(&key, LIST_TTL, args, |rows| {
                let mut list: Vec<Country> = rows
                    .iter()
                    .filter_map(|r| {
                        let code = r.get("Country Code")?.to_uppercase();
                        let name = r.get("Country Name").cloned().unwrap_or_else(|| code.clone());
                        (code.len() == 2).then_some(Country { code, name })
                    })
                    .collect();
                list.sort_by_key(|c| c.name.clone());
                list
            })
            .await;
        match result {
            Ok(list) => {
                if fresh && !list.is_empty() {
                    if let Err(e) = settings::save_cache(&file, &list) {
                        eprintln!("cyberghost-vpn-gui: {e}");
                    }
                }
                Ok(list)
            }
            Err(e) => settings::load_cache::<Vec<Country>>(&file).filter(|l| !l.is_empty()).ok_or(e),
        }
    }

    pub async fn streaming_services(&self, protocol: &str) -> Result<Vec<StreamingService>, String> {
        let key = format!("services:{protocol}");
        let mut args = Self::base_args(protocol, "streaming", None);
        args.push("--country-code".into());
        self.fetch(&key, LIST_TTL, args, |rows| {
            let mut list: Vec<StreamingService> = rows
                .iter()
                .filter_map(|r| {
                    Some(StreamingService {
                        name: r.get("Service")?.clone(),
                        country_code: r.get("Country Code")?.to_uppercase(),
                    })
                })
                .collect();
            list.sort_by_key(|s| s.name.to_lowercase());
            list.dedup_by(|a, b| a.name == b.name);
            list
        })
        .await
    }

    pub async fn cities(
        &self,
        protocol: &str,
        server_type: &str,
        country: &str,
        service: Option<&str>,
    ) -> Result<Vec<City>, String> {
        let key = format!("cities:{protocol}:{server_type}:{country}:{}", service.unwrap_or(""));
        let mut args = Self::base_args(protocol, server_type, service);
        args.push("--country-code".into());
        args.push(country.to_lowercase());
        self.fetch(&key, LOAD_TTL, args, |rows| {
            let mut list: Vec<City> = rows
                .iter()
                .filter_map(|r| {
                    let name = r.get("City")?.clone();
                    let instances = first_col(r, &["Instance", "Instances"])
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(0);
                    let load = percent(first_col(r, &["Load", "Users Load"]));
                    Some(City { name, instances, load })
                })
                .collect();
            list.sort_by_key(|c| c.name.clone());
            list
        })
        .await
    }

    pub async fn servers(
        &self,
        protocol: &str,
        server_type: &str,
        country: &str,
        city: &str,
        service: Option<&str>,
    ) -> Result<Vec<Server>, String> {
        let key = format!("servers:{protocol}:{server_type}:{country}:{city}:{}", service.unwrap_or(""));
        let mut args = Self::base_args(protocol, server_type, service);
        args.push("--country-code".into());
        args.push(country.to_lowercase());
        args.push("--city".into());
        args.push(city.to_lowercase());
        self.fetch(&key, LOAD_TTL, args, |rows| {
            let mut list: Vec<Server> = rows
                .iter()
                .filter_map(|r| {
                    let name = first_col(r, &["Instance", "Instances"])?.clone();
                    if name.parse::<u32>().is_ok() {
                        return None;
                    }
                    Some(Server {
                        name,
                        city: r.get("City").cloned().unwrap_or_default(),
                        load: percent(first_col(r, &["Load", "Users Load"])),
                    })
                })
                .collect();
            list.sort_by_key(|s| natural_key(&s.name));
            list.dedup_by(|a, b| a.name == b.name);
            list
        })
        .await
    }
}

/// Sort key that orders "s9" before "s10".
pub fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(ch);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_city_table() {
        let t = "+-----+------------+----------+------+\n| No. |    City    | Instance | Load |\n+-----+------------+----------+------+\n|  1  | Marseille  |    52    | 30%  |\n|  2  |   Paris    |   354    | 31%  |\n+-----+------------+----------+------+\n";
        let rows = parse_table(t).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["City"], "Paris");
        assert_eq!(rows[1]["Instance"], "354");
        assert_eq!(percent(rows[0].get("Load")), 30);
    }

    #[test]
    fn parses_country_names_with_spaces() {
        let t = "+-----+----------------------+--------------+\n| No. |     Country Name     | Country Code |\n+-----+----------------------+--------------+\n|  2  | United Arab Emirates |      AE      |\n+-----+----------------------+--------------+";
        let rows = parse_table(t).unwrap();
        assert_eq!(rows[0]["Country Name"], "United Arab Emirates");
        assert_eq!(rows[0]["Country Code"], "AE");
    }

    #[test]
    fn no_table_is_error() {
        assert!(parse_table("The CyberGhost API returned an unexpected (empty or non-JSON) response [HTTP 204].").is_none());
        assert_eq!(
            error_message("The CyberGhost API returned an unexpected (empty or non-JSON) response [HTTP 204].\nPlease try again later."),
            "No servers are available for this selection."
        );
    }

    #[test]
    fn natural_sort() {
        let mut v = vec!["paris-s404-i10", "paris-s404-i9", "paris-s40-i1"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, vec!["paris-s40-i1", "paris-s404-i9", "paris-s404-i10"]);
    }

    /// Runs against the installed CLI and a logged-in account:
    /// `cargo test -- --ignored live_cli`
    #[test]
    #[ignore]
    fn live_cli() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let cli = CliClient::new();
            for proto in ["openvpn", "wireguard"] {
                let countries = cli.countries(proto, "traffic").await.expect("countries");
                assert!(countries.len() > 50, "{proto}: {} countries", countries.len());
                assert!(countries.iter().any(|c| c.code == "FR" && c.name == "France"));
            }
            let torrent = cli.countries("wireguard", "torrent").await.unwrap();
            assert!(!torrent.is_empty());
            let cities = cli.cities("wireguard", "traffic", "FR", None).await.unwrap();
            assert!(cities.iter().any(|c| c.name == "Paris" && c.instances > 0));
            let servers = cli.servers("wireguard", "traffic", "FR", "Paris", None).await.unwrap();
            assert!(servers.len() > 5 && servers[0].name.starts_with("paris-"), "{:?}", &servers[..2.min(servers.len())]);
            let services = cli.streaming_services("wireguard").await.unwrap();
            assert!(services.iter().any(|s| s.name == "Netflix US" && s.country_code == "US"));
            let scities = cli.cities("wireguard", "streaming", "US", Some("Netflix US")).await.unwrap();
            assert!(!scities.is_empty());
            let sservers = cli.servers("wireguard", "streaming", "US", &scities[0].name, Some("Netflix US")).await.unwrap();
            assert!(!sservers.is_empty());
            let missing = cli.cities("wireguard", "traffic", "ZZ", None).await;
            assert!(missing.is_err());
            println!(
                "countries ok, {} FR cities, {} Paris servers, {} services, {} {} servers",
                cities.len(),
                servers.len(),
                services.len(),
                sservers.len(),
                scities[0].name
            );
        });
    }
}
