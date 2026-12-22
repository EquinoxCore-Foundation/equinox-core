#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use serde::{Deserialize, Serialize};

/// Compile-time embedded canonical GitOps labels registry (`config/labels.json`).
pub const EMBEDDED_LABELS_JSON: &str = include_str!("../../../config/labels.json");

pub const LABELS_CACHE_CONTROL: &str = "public, max-age=300, stale-while-revalidate=60";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelCategory {
    Faucet,
    Vault,
    Timelock,
    Liquidity,
    BurnDisabled,
    Ecosystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelNetwork {
    Testnet,
    Mainnet,
}

impl LabelNetwork {
    pub fn from_query(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "testnet" => Ok(Self::Testnet),
            "mainnet" => Ok(Self::Mainnet),
            other => Err(format!(
                "Invalid network filter '{other}'; expected 'testnet' or 'mainnet'"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressLabelEntry {
    pub address: String,
    pub label: String,
    pub category: LabelCategory,
    pub network: LabelNetwork,
    pub verified: bool,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelsDocument {
    pub schema_version: u32,
    pub updated_at: String,
    pub labels: Vec<AddressLabelEntry>,
}

#[derive(Debug, Clone)]
pub struct CachedLabelsPayload {
    pub body: Bytes,
    pub etag: String,
}

/// Read-only in-memory cache of the GitOps `labels.json` registry.
/// Loaded once at startup so GET `/api/v1/labels` never hits disk per request.
#[derive(Debug, Clone)]
pub struct PublicLabelsStore {
    all: CachedLabelsPayload,
    testnet: CachedLabelsPayload,
    mainnet: CachedLabelsPayload,
}

impl PublicLabelsStore {
    /// Loads from `EQUINOX_LABELS_PATH` or standard workspace `config/labels.json` paths,
    /// falling back gracefully to the compile-time embedded `config/labels.json`.
    pub fn load_default() -> Self {
        if let Ok(custom_path) = std::env::var("EQUINOX_LABELS_PATH") {
            let trimmed = custom_path.trim();
            if !trimmed.is_empty() {
                if let Ok(store) = Self::from_file(Path::new(trimmed)) {
                    return store;
                }
            }
        }

        for candidate in candidate_disk_paths() {
            if candidate.is_file() {
                if let Ok(store) = Self::from_file(&candidate) {
                    return store;
                }
            }
        }

        Self::from_embedded().expect("embedded config/labels.json must pass schema validation")
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read labels file '{}': {e}", path.display()))?;
        Self::from_json_str(&raw)
    }

    pub fn from_embedded() -> Result<Self, String> {
        Self::from_json_str(EMBEDDED_LABELS_JSON)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let doc = parse_and_validate_labels_json(raw)?;
        Ok(Self::from_document(&doc))
    }

    pub fn from_document(doc: &LabelsDocument) -> Self {
        let all = build_cached_payload(doc);
        let testnet_doc = LabelsDocument {
            schema_version: doc.schema_version,
            updated_at: doc.updated_at.clone(),
            labels: doc
                .labels
                .iter()
                .filter(|e| e.network == LabelNetwork::Testnet)
                .cloned()
                .collect(),
        };
        let mainnet_doc = LabelsDocument {
            schema_version: doc.schema_version,
            updated_at: doc.updated_at.clone(),
            labels: doc
                .labels
                .iter()
                .filter(|e| e.network == LabelNetwork::Mainnet)
                .cloned()
                .collect(),
        };

        Self {
            all,
            testnet: build_cached_payload(&testnet_doc),
            mainnet: build_cached_payload(&mainnet_doc),
        }
    }

    pub fn get_payload(&self, network: Option<LabelNetwork>) -> &CachedLabelsPayload {
        match network {
            None => &self.all,
            Some(LabelNetwork::Testnet) => &self.testnet,
            Some(LabelNetwork::Mainnet) => &self.mainnet,
        }
    }
}

fn candidate_disk_paths() -> Vec<PathBuf> {
    vec![
        PathBuf::from("config/labels.json"),
        PathBuf::from("../../config/labels.json"),
        PathBuf::from("../../../config/labels.json"),
    ]
}

fn build_cached_payload(doc: &LabelsDocument) -> CachedLabelsPayload {
    let serialized = serde_json::to_vec(doc).expect("LabelsDocument serialization cannot fail");
    let hash_hex = blake3::hash(&serialized).to_hex();
    CachedLabelsPayload {
        body: Bytes::from(serialized),
        etag: format!("\"{hash_hex}\""),
    }
}

/// Checks HTTP `If-None-Match` against a strong quoted ETag.
pub fn etag_matches(if_none_match: &str, current_etag: &str) -> bool {
    let target = current_etag.trim();
    for raw_part in if_none_match.split(',') {
        let candidate = raw_part.trim();
        let normalized = candidate.strip_prefix("W/").unwrap_or(candidate).trim();
        if normalized == "*" || normalized == target {
            return true;
        }
    }
    false
}

/// Parses and strictly validates the GitOps `labels.json` schema:
/// - `schema_version` must be `1`
/// - `updated_at` must be a non-empty ISO-8601 timestamp
/// - No duplicate addresses
/// - Non-empty `address`, `label`, and `description`
/// - Valid `category` and `network` variants
pub fn parse_and_validate_labels_json(raw: &str) -> Result<LabelsDocument, String> {
    let mut doc: LabelsDocument = serde_json::from_str(raw)
        .map_err(|e| format!("Invalid labels.json format or enum value: {e}"))?;

    if doc.schema_version != 1 {
        return Err(format!(
            "Unsupported labels.json schema_version {}; expected 1",
            doc.schema_version
        ));
    }

    let updated_at = doc.updated_at.trim();
    if updated_at.len() < 10 || !updated_at.contains('T') || updated_at.chars().any(char::is_control)
    {
        return Err("labels.json updated_at must be a valid ISO-8601 timestamp".to_string());
    }
    doc.updated_at = updated_at.to_string();

    let mut seen_addresses = HashSet::with_capacity(doc.labels.len());
    for (idx, entry) in doc.labels.iter_mut().enumerate() {
        let addr = entry.address.trim();
        if addr.is_empty() || addr.chars().any(char::is_whitespace) {
            return Err(format!(
                "labels[{idx}] has empty or whitespace-containing address"
            ));
        }
        if !seen_addresses.insert(addr.to_string()) {
            return Err(format!(
                "Duplicate address '{addr}' found in labels.json at index {idx}"
            ));
        }

        let label = entry.label.trim();
        if label.is_empty() {
            return Err(format!(
                "labels[{idx}] (address '{addr}') has an empty label"
            ));
        }

        let description = entry.description.trim();
        if description.is_empty() {
            return Err(format!(
                "labels[{idx}] (address '{addr}') has an empty description"
            ));
        }

        entry.address = addr.to_string();
        entry.label = label.to_string();
        entry.description = description.to_string();
    }

    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_repo_labels_json_is_valid_and_has_required_placeholders() {
        let doc = parse_and_validate_labels_json(EMBEDDED_LABELS_JSON)
            .expect("canonical config/labels.json must be valid");
        assert_eq!(doc.schema_version, 1);
        assert!(doc.labels.len() >= 3);

        assert!(doc.labels.iter().any(|e| {
            e.label == "Testnet Faucet"
                && e.category == LabelCategory::Faucet
                && e.network == LabelNetwork::Testnet
                && e.verified
        }));
        assert!(doc.labels.iter().any(|e| {
            e.label == "Genesis Timelock Vault"
                && e.category == LabelCategory::Timelock
                && e.network == LabelNetwork::Mainnet
                && e.verified
        }));
        assert!(doc.labels.iter().any(|e| {
            e.label == "Community Liquidity Vault"
                && e.category == LabelCategory::Liquidity
                && e.network == LabelNetwork::Mainnet
                && e.verified
        }));
    }

    #[test]
    fn rejects_duplicate_address() {
        let raw = r#"{
            "schema_version": 1,
            "updated_at": "2026-12-22T12:00:00Z",
            "labels": [
                {
                    "address": "teqxmpskAehwhVSGFFCcieHmDLPAyhgkE7GcaB",
                    "label": "Testnet Faucet",
                    "category": "faucet",
                    "network": "testnet",
                    "verified": true,
                    "description": "First entry"
                },
                {
                    "address": "teqxmpskAehwhVSGFFCcieHmDLPAyhgkE7GcaB",
                    "label": "Duplicate Faucet",
                    "category": "faucet",
                    "network": "testnet",
                    "verified": true,
                    "description": "Duplicate address entry"
                }
            ]
        }"#;

        let err = parse_and_validate_labels_json(raw).unwrap_err();
        assert!(err.contains("Duplicate address"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_empty_label() {
        let raw = r#"{
            "schema_version": 1,
            "updated_at": "2026-12-22T12:00:00Z",
            "labels": [
                {
                    "address": "teqxmpskAehwhVSGFFCcieHmDLPAyhgkE7GcaB",
                    "label": "   ",
                    "category": "faucet",
                    "network": "testnet",
                    "verified": true,
                    "description": "Valid description"
                }
            ]
        }"#;

        let err = parse_and_validate_labels_json(raw).unwrap_err();
        assert!(err.contains("empty label"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_invalid_category() {
        let raw = r#"{
            "schema_version": 1,
            "updated_at": "2026-12-22T12:00:00Z",
            "labels": [
                {
                    "address": "teqxmpskAehwhVSGFFCcieHmDLPAyhgkE7GcaB",
                    "label": "Unknown Category",
                    "category": "centralized_exchange",
                    "network": "testnet",
                    "verified": true,
                    "description": "Invalid category should fail"
                }
            ]
        }"#;

        let err = parse_and_validate_labels_json(raw).unwrap_err();
        assert!(
            err.contains("unknown variant") || err.contains("Invalid labels.json"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn accepts_all_allowed_categories_and_networks() {
        let raw = r#"{
            "schema_version": 1,
            "updated_at": "2026-12-22T12:00:00Z",
            "labels": [
                {"address": "addr1", "label": "F", "category": "faucet", "network": "testnet", "verified": true, "description": "d"},
                {"address": "addr2", "label": "V", "category": "vault", "network": "mainnet", "verified": true, "description": "d"},
                {"address": "addr3", "label": "T", "category": "timelock", "network": "mainnet", "verified": true, "description": "d"},
                {"address": "addr4", "label": "L", "category": "liquidity", "network": "mainnet", "verified": true, "description": "d"},
                {"address": "addr5", "label": "B", "category": "burn_disabled", "network": "mainnet", "verified": false, "description": "d"},
                {"address": "addr6", "label": "E", "category": "ecosystem", "network": "testnet", "verified": true, "description": "d"}
            ]
        }"#;

        let doc = parse_and_validate_labels_json(raw).expect("all allowed categories must parse");
        assert_eq!(doc.labels.len(), 6);
    }
}
