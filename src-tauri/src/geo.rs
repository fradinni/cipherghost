//! Public IP and location lookup, plus the "Best location" country choice.

use crate::models::GeoInfo;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

static COORDS: LazyLock<HashMap<String, (f64, f64)>> = LazyLock::new(|| {
    let raw: HashMap<String, [f64; 2]> =
        serde_json::from_str(include_str!("../../src/data/country-coords.json")).unwrap_or_default();
    raw.into_iter().map(|(k, v)| (k, (v[0], v[1]))).collect()
});

pub fn country_coords(code: &str) -> Option<(f64, f64)> {
    COORDS.get(&code.to_uppercase()).copied()
}

pub fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let r = 6371.0_f64;
    let (lat1, lon1) = (a.0.to_radians(), a.1.to_radians());
    let (lat2, lon2) = (b.0.to_radians(), b.1.to_radians());
    let h = ((lat2 - lat1) / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * ((lon2 - lon1) / 2.0).sin().powi(2);
    2.0 * r * h.sqrt().asin()
}

/// No idle connections are kept: a connection opened before the tunnel came
/// up (or went down) would report the wrong address or hang.
static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(4))
        .pool_max_idle_per_host(0)
        .build()
        .ok()
});

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(String::from).filter(|x| !x.is_empty())
}

pub async fn lookup() -> Option<GeoInfo> {
    let client = CLIENT.as_ref()?;

    if let Ok(resp) = client.get("https://ipinfo.io/json").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if let Some(ip) = s(&v, "ip") {
                let (lat, lon) = s(&v, "loc")
                    .and_then(|loc| {
                        let (a, b) = loc.split_once(',')?;
                        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
                    })
                    .map(|(a, b)| (Some(a), Some(b)))
                    .unwrap_or((None, None));
                return Some(GeoInfo {
                    ip,
                    city: s(&v, "city"),
                    region: s(&v, "region"),
                    country: s(&v, "country"),
                    org: s(&v, "org"),
                    lat,
                    lon,
                });
            }
        }
    }

    if let Ok(resp) = client.get("https://ipwho.is/").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if let Some(ip) = s(&v, "ip") {
                return Some(GeoInfo {
                    ip,
                    city: s(&v, "city"),
                    region: s(&v, "region"),
                    country: s(&v, "country_code"),
                    org: v.get("connection").and_then(|c| s(c, "org")),
                    lat: v.get("latitude").and_then(Value::as_f64),
                    lon: v.get("longitude").and_then(Value::as_f64),
                });
            }
        }
    }

    if let Ok(resp) = client.get("https://api.ipify.org?format=json").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if let Some(ip) = s(&v, "ip") {
                return Some(GeoInfo { ip, ..Default::default() });
            }
        }
    }
    None
}

/// Picks the CyberGhost country closest to the user.
pub fn nearest_country(home: Option<&GeoInfo>, available: &[String]) -> Option<String> {
    if available.is_empty() {
        return None;
    }
    let home_point = home.and_then(|h| match (h.lat, h.lon) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => h.country.as_deref().and_then(country_coords),
    });
    if let Some(cc) = home.and_then(|h| h.country.clone()) {
        if available.iter().any(|c| c.eq_ignore_ascii_case(&cc)) {
            return Some(cc.to_uppercase());
        }
    }
    if let Some(p) = home_point {
        return available
            .iter()
            .filter_map(|c| country_coords(c).map(|q| (c.clone(), distance_km(p, q))))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(c, _)| c);
    }
    ["DE", "US", "NL", "GB", "FR"]
        .iter()
        .find(|c| available.iter().any(|a| a == *c))
        .map(|c| c.to_string())
        .or_else(|| available.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_country_prefers_home_then_distance() {
        let avail: Vec<String> = ["FR", "DE", "US"].iter().map(|s| s.to_string()).collect();
        let fr = GeoInfo { ip: "x".into(), country: Some("FR".into()), ..Default::default() };
        assert_eq!(nearest_country(Some(&fr), &avail).as_deref(), Some("FR"));
        let be = GeoInfo { ip: "x".into(), country: Some("BE".into()), lat: Some(50.85), lon: Some(4.35), ..Default::default() };
        assert_eq!(nearest_country(Some(&be), &avail).as_deref(), Some("FR"));
        let ca = GeoInfo { ip: "x".into(), country: Some("CA".into()), lat: Some(45.5), lon: Some(-73.6), ..Default::default() };
        assert_eq!(nearest_country(Some(&ca), &avail).as_deref(), Some("US"));
        assert!((distance_km((48.86, 2.35), (51.51, -0.13)) - 343.0).abs() < 10.0);
    }
}
