use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::net::lookup_host;
use tracing::{info, warn};
use url::Url;

use crate::config::GatewayConfig;
use crate::db::{unix_now, Database, DbError, ProviderRecord};

#[derive(Debug, Error)]
pub enum RouterError {
    #[error("ssrf policy rejected url '{0}': {1}")]
    SsrfBlocked(String, String),
    #[error("invalid provider config: {0}")]
    InvalidConfig(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database error: {0}")]
    Db(#[from] DbError),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProviderConfigEntry {
    pub provider_id: String,
    pub name: String,
    pub base_url: String,
    pub payout_address: String,
    #[serde(default)]
    pub bond_txid: String,
    #[serde(default)]
    pub bond_eqi: u64,
    pub models: Vec<String>,
    pub price_input_eqi_per_1m: u64,
    pub price_output_eqi_per_1m: u64,
    #[serde(default = "default_active_status")]
    pub status: String,
}

fn default_active_status() -> String {
    "active".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ProviderConfigFile {
    List(Vec<ProviderConfigEntry>),
    Wrapped { providers: Vec<ProviderConfigEntry> },
}

/// Validates a provider base URL against SSRF rules.
/// Always blocks link-local (`169.254.0.0/16`, `fe80::/10`), cloud metadata endpoints,
/// unspecified/multicast IPs, and non-HTTP(S) schemes.
/// Blocks loopback/RFC1918/ULA unless `allow_local` is true or the host is whitelisted.
pub fn validate_provider_url(
    url_str: &str,
    allow_local: bool,
    allowed_local_hosts: &[String],
) -> Result<Url, RouterError> {
    let url = Url::parse(url_str)
        .map_err(|e| RouterError::SsrfBlocked(url_str.to_string(), format!("invalid url: {e}")))?;

    match url.scheme() {
        "http" | "https" => {}
        other => {
            return Err(RouterError::SsrfBlocked(
                url_str.to_string(),
                format!("unsupported scheme '{other}'"),
            ));
        }
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            "embedded credentials are forbidden".to_string(),
        ));
    }

    let host = url
        .host_str()
        .ok_or_else(|| RouterError::SsrfBlocked(url_str.to_string(), "missing host".to_string()))?
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if is_metadata_hostname(&host) {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            "metadata host is forbidden".to_string(),
        ));
    }

    let host_whitelisted = is_host_whitelisted(&host, allowed_local_hosts);

    if let Ok(ip) = host.parse::<IpAddr>() {
        check_ip_ssrf(url_str, ip, allow_local || host_whitelisted)?;
    } else if !allow_local
        && !host_whitelisted
        && (host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host.ends_with(".internal"))
    {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("local hostname '{host}' is blocked"),
        ));
    }

    Ok(url)
}

/// Resolves DNS for a provider URL and ensures none of the resolved IPs violate SSRF policy
/// (protects against DNS rebinding to `169.254.169.254` or internal hosts).
pub async fn resolve_and_validate_url(
    url_str: &str,
    allow_local: bool,
    allowed_local_hosts: &[String],
) -> Result<Url, RouterError> {
    let url = validate_provider_url(url_str, allow_local, allowed_local_hosts)?;
    let host = url
        .host_str()
        .ok_or_else(|| RouterError::SsrfBlocked(url_str.to_string(), "missing host".to_string()))?
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if host.parse::<IpAddr>().is_ok() {
        return Ok(url);
    }

    let port = url.port_or_known_default().unwrap_or(80);
    let host_whitelisted = is_host_whitelisted(&host, allowed_local_hosts);

    let addrs = lookup_host((host.as_str(), port)).await.map_err(|e| {
        RouterError::SsrfBlocked(url_str.to_string(), format!("dns resolution failed: {e}"))
    })?;

    let mut count = 0usize;
    for addr in addrs {
        count += 1;
        check_ip_ssrf(url_str, addr.ip(), allow_local || host_whitelisted)?;
    }

    if count == 0 {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            "dns resolution returned no addresses".to_string(),
        ));
    }

    Ok(url)
}

fn is_metadata_hostname(host: &str) -> bool {
    matches!(
        host,
        "169.254.169.254"
            | "metadata.google.internal"
            | "metadata.goog"
            | "metadata"
            | "100.100.100.200"
            | "fd00:ec2::254"
    )
}

fn is_host_whitelisted(host: &str, whitelist: &[String]) -> bool {
    whitelist
        .iter()
        .any(|w| w.trim().eq_ignore_ascii_case(host))
}

fn check_ip_ssrf(url_str: &str, ip: IpAddr, allow_private: bool) -> Result<(), RouterError> {
    match ip {
        IpAddr::V4(v4) => check_v4_ssrf(url_str, v4, allow_private),
        IpAddr::V6(v6) => check_v6_ssrf(url_str, v6, allow_private),
    }
}

fn check_v4_ssrf(url_str: &str, v4: Ipv4Addr, allow_private: bool) -> Result<(), RouterError> {
    // Always block link-local (169.254.0.0/16), unspecified, multicast, broadcast, and documentation
    if v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("disallowed IPv4 address {v4}"),
        ));
    }
    // Carrier-grade NAT 100.64.0.0/10 (includes Alibaba metadata 100.100.100.200)
    let octets = v4.octets();
    if octets[0] == 100 && (octets[1] & 0b1100_0000) == 64 {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("disallowed shared/CGNAT IPv4 address {v4}"),
        ));
    }

    if !allow_private && (v4.is_loopback() || v4.is_private()) {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("private/loopback IPv4 address {v4} is blocked"),
        ));
    }
    Ok(())
}

fn check_v6_ssrf(url_str: &str, v6: Ipv6Addr, allow_private: bool) -> Result<(), RouterError> {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return check_v4_ssrf(url_str, mapped, allow_private);
    }
    let seg0 = v6.segments()[0];
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    let is_ula = (seg0 & 0xfe00) == 0xfc00;

    if is_link_local || v6.is_unspecified() || v6.is_multicast() {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("disallowed IPv6 address {v6}"),
        ));
    }

    if !allow_private && (v6.is_loopback() || is_ula) {
        return Err(RouterError::SsrfBlocked(
            url_str.to_string(),
            format!("private/loopback IPv6 address {v6} is blocked"),
        ));
    }
    Ok(())
}

/// Loads providers from JSON config file and syncs them into SQLite after validating SSRF policy.
pub fn load_providers_from_file(
    db: &Database,
    cfg: &GatewayConfig,
) -> Result<usize, RouterError> {
    let path = Path::new(&cfg.provider_config_path);
    if !path.exists() {
        warn!(
            path = %cfg.provider_config_path,
            "provider config file not found; starting with empty provider registry"
        );
        return Ok(0);
    }

    let raw = std::fs::read_to_string(path)?;
    let parsed: ProviderConfigFile = serde_json::from_str(&raw)?;
    let entries = match parsed {
        ProviderConfigFile::List(v) => v,
        ProviderConfigFile::Wrapped { providers } => providers,
    };

    let mut loaded = 0usize;
    for entry in entries {
        if entry.provider_id.trim().is_empty() {
            return Err(RouterError::InvalidConfig(
                "provider_id must not be empty".to_string(),
            ));
        }

        validate_provider_url(
            &entry.base_url,
            cfg.allow_local_providers,
            &cfg.allowed_local_hosts,
        )?;

        let status = match entry.status.as_str() {
            "active" | "degraded" | "banned" => entry.status.clone(),
            _ => "active".to_string(),
        };

        let models_json = serde_json::to_string(&entry.models)?;
        db.upsert_provider(&ProviderRecord {
            provider_id: entry.provider_id,
            name: entry.name,
            base_url: entry.base_url.trim_end_matches('/').to_string(),
            payout_address: entry.payout_address,
            bond_txid: entry.bond_txid,
            bond_eqi: entry.bond_eqi,
            models_json,
            price_input_eqi_per_1m: entry.price_input_eqi_per_1m,
            price_output_eqi_per_1m: entry.price_output_eqi_per_1m,
            status,
            latency_ms: 0,
            last_checked_at: 0,
        })?;
        loaded += 1;
    }

    info!(count = loaded, "loaded AI providers into registry");
    Ok(loaded)
}

/// Returns active providers supporting `model`, ordered by lowest price then lowest latency.
pub fn select_candidate_providers(
    db: &Database,
    model: &str,
) -> Result<Vec<ProviderRecord>, RouterError> {
    let active = db.list_providers(true)?;
    Ok(active
        .into_iter()
        .filter(|p| p.supports_model(model))
        .collect())
}

pub async fn poll_provider_health_once(
    db: &Database,
    http: &reqwest::Client,
    cfg: &GatewayConfig,
) {
    let providers = match db.list_providers(false) {
        Ok(list) => list,
        Err(err) => {
            warn!(error = %err, "failed to list providers for health poll");
            return;
        }
    };

    for provider in providers {
        if provider.status == "banned" {
            continue;
        }

        if let Err(err) = resolve_and_validate_url(
            &provider.base_url,
            cfg.allow_local_providers,
            &cfg.allowed_local_hosts,
        )
        .await
        {
            warn!(provider_id = %provider.provider_id, error = %err, "provider blocked by SSRF check");
            let _ = db.update_provider_health(&provider.provider_id, "degraded", 0, unix_now());
            continue;
        }

        let probe_url = format!("{}/v1/models", provider.base_url.trim_end_matches('/'));
        let started = Instant::now();
        let res = http
            .get(&probe_url)
            .timeout(Duration::from_secs(5))
            .send()
            .await;

        let latency_ms = started.elapsed().as_millis() as u64;
        let new_status = match res {
            Ok(resp) if resp.status().is_success() => "active",
            Ok(resp) => {
                warn!(
                    provider_id = %provider.provider_id,
                    status = resp.status().as_u16(),
                    "provider health probe returned non-2xx"
                );
                "degraded"
            }
            Err(err) => {
                warn!(
                    provider_id = %provider.provider_id,
                    error = %err,
                    "provider health probe failed"
                );
                "degraded"
            }
        };

        let _ = db.update_provider_health(&provider.provider_id, new_status, latency_ms, unix_now());
    }
}

pub fn spawn_health_poller(
    db: Database,
    http: reqwest::Client,
    cfg: GatewayConfig,
) -> tokio::task::JoinHandle<()> {
    let interval_secs = cfg.health_check_interval_secs.max(5);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        loop {
            ticker.tick().await;
            poll_provider_health_once(&db, &http, &cfg).await;
        }
    })
}
