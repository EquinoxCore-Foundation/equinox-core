use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    InvalidTicker,
    TickerAlreadyExists,
    ZeroSupply,
    TokenNotFound,
    InsufficientBalance,
    ArithmeticOverflow,
    InvalidAmount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeTokenMeta {
    pub asset_id: String,
    pub name: String,
    pub ticker: String,
    pub decimals: u8,
    pub total_supply: u128,
    pub creator: String,
    pub mintable: bool,
    pub freezable: bool,
}

/// SPL-style Native Asset Registry enforced directly by Equinox Node consensus.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct NativeTokenRegistry {
    /// asset_id -> metadata
    pub assets: HashMap<String, NativeTokenMeta>,
    /// uppercase ticker -> asset_id (prevents duplicate tickers)
    pub ticker_index: HashMap<String, String>,
    /// (asset_id, owner_address) -> balance
    /// Serialized as a Vec of (asset_id, owner, balance) tuples for JSON compatibility.
    #[serde(
        serialize_with = "serialize_balances",
        deserialize_with = "deserialize_balances"
    )]
    pub balances: HashMap<(String, String), u128>,
    /// Replay protection for signed mutating token RPC calls: (actor_address, nonce)
    #[serde(
        default,
        serialize_with = "serialize_auth_nonces",
        deserialize_with = "deserialize_auth_nonces"
    )]
    pub used_auth_nonces: HashSet<(String, u64)>,
    /// FIFO eviction queue persisted to disk so capping `used_auth_nonces` never clears all replay nonces globally
    /// and never becomes unbounded after restart.
    #[serde(default)]
    pub auth_nonce_order: VecDeque<(String, u64)>,
}

fn serialize_auth_nonces<S>(
    nonces: &HashSet<(String, u64)>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    use serde::ser::SerializeSeq;
    let mut entries: Vec<&(String, u64)> = nonces.iter().collect();
    entries.sort();
    let mut seq = serializer.serialize_seq(Some(entries.len()))?;
    for entry in entries {
        seq.serialize_element(entry)?;
    }
    seq.end()
}

fn deserialize_auth_nonces<'de, D>(
    deserializer: D,
) -> Result<HashSet<(String, u64)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let entries: Vec<(String, u64)> = Deserialize::deserialize(deserializer)?;
    Ok(entries.into_iter().collect())
}

fn serialize_balances<S>(
    balances: &HashMap<(String, String), u128>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    use serde::ser::SerializeSeq;
    let mut entries: Vec<(&(String, String), &u128)> = balances.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut seq = serializer.serialize_seq(Some(entries.len()))?;
    for ((asset_id, owner), balance) in entries {
        seq.serialize_element(&(asset_id, owner, balance))?;
    }
    seq.end()
}

fn deserialize_balances<'de, D>(
    deserializer: D,
) -> Result<HashMap<(String, String), u128>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let entries: Vec<(String, String, u128)> = Deserialize::deserialize(deserializer)?;
    let mut map = HashMap::with_capacity(entries.len());
    for (asset_id, owner, balance) in entries {
        map.insert((asset_id, owner), balance);
    }
    Ok(map)
}

impl NativeTokenRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Deterministic 64-hex AssetId without external crate dependencies.
    /// Cryptographic BLAKE3 AssetId with domain separation.
    pub fn compute_asset_id(creator: &str, ticker: &str, nonce: u64) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"EQUINOX_NATIVE_ASSET_V1");
        hasher.update(creator.as_bytes());
        hasher.update(b":");
        hasher.update(ticker.as_bytes());
        hasher.update(&nonce.to_le_bytes());
        let hash = hasher.finalize();
        format!("eqx_asset_{}", &hash.to_hex()[..32])
    }

    /// Deploys a new fixed-cap, anti-rug native token and credits creator.
    pub fn deploy_token(
        &mut self,
        creator: String,
        name: String,
        ticker: String,
        decimals: u8,
        total_supply: u128,
        nonce: u64,
    ) -> Result<NativeTokenMeta, TokenError> {
        let clean_ticker = ticker.trim().to_uppercase();
        if clean_ticker.len() < 2 || clean_ticker.len() > 10 || !clean_ticker.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(TokenError::InvalidTicker);
        }
        if total_supply == 0 {
            return Err(TokenError::ZeroSupply);
        }
        if self.ticker_index.contains_key(&clean_ticker) {
            return Err(TokenError::TickerAlreadyExists);
        }

        let asset_id = Self::compute_asset_id(&creator, &clean_ticker, nonce);
        let meta = NativeTokenMeta {
            asset_id: asset_id.clone(),
            name: name.trim().to_string(),
            ticker: clean_ticker.clone(),
            decimals,
            total_supply,
            creator: creator.clone(),
            mintable: false,
            freezable: false,
        };

        self.ticker_index.insert(clean_ticker, asset_id.clone());
        self.assets.insert(asset_id.clone(), meta.clone());
        self.balances.insert((asset_id, creator), total_supply);

        Ok(meta)
    }

    /// Transfers native token balance atomically with checked arithmetic.
    pub fn transfer(
        &mut self,
        asset_id: &str,
        from: &str,
        to: &str,
        amount: u128,
    ) -> Result<(), TokenError> {
        if amount == 0 {
            return Err(TokenError::InvalidAmount);
        }
        if !self.assets.contains_key(asset_id) {
            return Err(TokenError::TokenNotFound);
        }

        let from_key = (asset_id.to_string(), from.to_string());
        let to_key = (asset_id.to_string(), to.to_string());

        let sender_bal = *self.balances.get(&from_key).unwrap_or(&0);
        let new_sender_bal = sender_bal
            .checked_sub(amount)
            .ok_or(TokenError::InsufficientBalance)?;

        let receiver_bal = *self.balances.get(&to_key).unwrap_or(&0);
        let new_receiver_bal = receiver_bal
            .checked_add(amount)
            .ok_or(TokenError::ArithmeticOverflow)?;

        self.balances.insert(from_key, new_sender_bal);
        self.balances.insert(to_key, new_receiver_bal);
        Ok(())
    }

    pub fn balance_of(&self, asset_id: &str, owner: &str) -> u128 {
        *self
            .balances
            .get(&(asset_id.to_string(), owner.to_string()))
            .unwrap_or(&0)
    }

    pub fn is_auth_nonce_used(&self, actor: &str, nonce: u64) -> bool {
        self.used_auth_nonces.contains(&(actor.to_string(), nonce))
    }

    pub fn rebuild_auth_nonce_order_if_needed(&mut self) {
        if self.used_auth_nonces.is_empty() {
            self.auth_nonce_order.clear();
            return;
        }
        let mut seen: HashSet<(String, u64)> = HashSet::with_capacity(self.used_auth_nonces.len());
        let mut normalized = VecDeque::with_capacity(self.used_auth_nonces.len());
        for entry in self.auth_nonce_order.drain(..) {
            if self.used_auth_nonces.contains(&entry) && seen.insert(entry.clone()) {
                normalized.push_back(entry);
            }
        }
        if seen.len() < self.used_auth_nonces.len() {
            let mut missing: Vec<(String, u64)> = self
                .used_auth_nonces
                .iter()
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect();
            missing.sort();
            for entry in missing {
                normalized.push_back(entry);
            }
        }
        self.auth_nonce_order = normalized;
    }

    pub fn record_auth_nonce(&mut self, actor: &str, nonce: u64) -> bool {
        const MAX_AUTH_NONCES: usize = 1_000_000;
        self.record_auth_nonce_with_cap(actor, nonce, MAX_AUTH_NONCES)
    }

    pub fn record_auth_nonce_with_cap(&mut self, actor: &str, nonce: u64, max_nonces: usize) -> bool {
        let cap = max_nonces.max(1);
        let key = (actor.to_string(), nonce);
        if self.used_auth_nonces.contains(&key) {
            return false;
        }
        if self.auth_nonce_order.len() != self.used_auth_nonces.len() {
            self.rebuild_auth_nonce_order_if_needed();
        }
        while self.used_auth_nonces.len() >= cap {
            if let Some(oldest) = self.auth_nonce_order.pop_front() {
                self.used_auth_nonces.remove(&oldest);
            } else {
                break;
            }
        }
        if self.used_auth_nonces.insert(key.clone()) {
            self.auth_nonce_order.push_back(key);
            true
        } else {
            false
        }
    }

    fn temp_path_for(base_path: &Path) -> std::path::PathBuf {
        let mut p = base_path.as_os_str().to_os_string();
        p.push(".tmp");
        std::path::PathBuf::from(p)
    }

    fn backup_path_for(base_path: &Path) -> std::path::PathBuf {
        let mut p = base_path.as_os_str().to_os_string();
        p.push(".bak");
        std::path::PathBuf::from(p)
    }

    /// Reverses a previous transfer (used during block disconnection / reorgs).
    pub fn undo_transfer(
        &mut self,
        asset_id: &str,
        from: &str,
        to: &str,
        amount: u128,
    ) -> Result<(), TokenError> {
        if amount == 0 {
            return Err(TokenError::InvalidAmount);
        }
        if !self.assets.contains_key(asset_id) {
            return Err(TokenError::TokenNotFound);
        }

        let from_key = (asset_id.to_string(), from.to_string());
        let to_key = (asset_id.to_string(), to.to_string());

        let receiver_bal = *self.balances.get(&to_key).unwrap_or(&0);
        let new_receiver_bal = receiver_bal
            .checked_sub(amount)
            .ok_or(TokenError::InsufficientBalance)?;

        let sender_bal = *self.balances.get(&from_key).unwrap_or(&0);
        let new_sender_bal = sender_bal
            .checked_add(amount)
            .ok_or(TokenError::ArithmeticOverflow)?;

        self.balances.insert(to_key, new_receiver_bal);
        self.balances.insert(from_key, new_sender_bal);
        Ok(())
    }

    /// Reverses a previous token deployment (used during block disconnection / reorgs).
    pub fn undo_deploy(
        &mut self,
        asset_id: &str,
        ticker: &str,
        creator: &str,
    ) -> Result<(), TokenError> {
        let clean_ticker = ticker.trim().to_uppercase();
        self.assets.remove(asset_id).ok_or(TokenError::TokenNotFound)?;
        self.ticker_index.remove(&clean_ticker);
        self.balances.remove(&(asset_id.to_string(), creator.to_string()));
        Ok(())
    }

    /// Creates an in-memory snapshot for checkpointing/rollback.
    pub fn create_checkpoint(&self) -> Self {
        self.clone()
    }

    /// Restores state from a snapshot checkpoint.
    pub fn restore_checkpoint(&mut self, checkpoint: Self) {
        *self = checkpoint;
    }

    /// Atomic disk persistence: writes to .tmp, calls fsync (sync_all), backs up to .bak, and renames.
    pub fn save_to_disk<P: AsRef<Path>>(&self, path: P) -> Result<(), String> {
        let target_path = path.as_ref();
        if let Some(parent) = target_path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create data dir: {}", e))?;
            }
        }

        let tmp_path = Self::temp_path_for(target_path);
        let bak_path = Self::backup_path_for(target_path);

        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Serialize error: {}", e))?;
        let json_bytes = json.as_bytes();

        // 1. Write to temporary file with explicit fsync (sync_all)
        {
            use std::io::Write;
            let mut tmp_file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp_path)
                .map_err(|e| format!("Failed to open tmp token registry file: {}", e))?;

            tmp_file
                .write_all(json_bytes)
                .map_err(|e| format!("Write tmp error: {}", e))?;

            tmp_file
                .sync_all()
                .map_err(|e| format!("fsync tmp error: {}", e))?;
        }

        // 2. Read-back verification
        let written = std::fs::read(&tmp_path)
            .map_err(|e| format!("Read-back verify error: {}", e))?;
        if written != json_bytes {
            let _ = std::fs::remove_file(&tmp_path);
            return Err("Token registry disk write verification mismatch".to_string());
        }

        // 3. Backup existing valid file to .bak before atomic rename
        if target_path.exists() {
            let _ = std::fs::copy(target_path, &bak_path);
        }

        // 4. Atomic rename .tmp -> target
        std::fs::rename(&tmp_path, target_path)
            .map_err(|e| format!("Rename error: {}", e))?;

        Ok(())
    }

    /// Load registry state from disk with automatic .bak crash recovery.
    pub fn load_from_disk<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let target_path = path.as_ref();
        let bak_path = Self::backup_path_for(target_path);

        let mut primary_err = None;

        // Try primary path first
        if target_path.exists() {
            match std::fs::read_to_string(target_path) {
                Ok(data) => {
                    if !data.trim().is_empty() {
                        match serde_json::from_str::<Self>(&data) {
                            Ok(mut reg) => {
                                reg.rebuild_auth_nonce_order_if_needed();
                                return Ok(reg);
                            }
                            Err(e) => primary_err = Some(format!("Primary JSON deserialize error: {}", e)),
                        }
                    } else {
                        primary_err = Some("Primary token registry file is empty (0 bytes)".to_string());
                    }
                }
                Err(e) => primary_err = Some(format!("Primary read error: {}", e)),
            }
        }

        // If primary failed or was truncated/corrupted, attempt automatic recovery from .bak
        if bak_path.exists() {
            if let Ok(bak_data) = std::fs::read_to_string(&bak_path) {
                if !bak_data.trim().is_empty() {
                    if let Ok(mut reg) = serde_json::from_str::<Self>(&bak_data) {
                        reg.rebuild_auth_nonce_order_if_needed();
                        // Successfully recovered from backup; restore primary file
                        let _ = std::fs::copy(&bak_path, target_path);
                        return Ok(reg);
                    }
                }
            }
        }

        Err(primary_err.unwrap_or_else(|| "Token registry file not found".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deploy_and_transfer_native_token() {
        let mut reg = NativeTokenRegistry::new();
        let meta = reg
            .deploy_token(
                "eqx1creator".to_string(),
                "Equinox Gold".to_string(),
                "EGD".to_string(),
                6,
                1_000_000,
                1,
            )
            .expect("deploy should succeed");

        assert!(!meta.mintable);
        assert!(!meta.freezable);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 1_000_000);

        // Duplicate ticker must fail
        let dup = reg.deploy_token(
            "eqx1other".to_string(),
            "Fake Gold".to_string(),
            "egd".to_string(),
            6,
            500,
            2,
        );
        assert_eq!(dup, Err(TokenError::TickerAlreadyExists));

        // Transfer must update both balances atomically
        reg.transfer(&meta.asset_id, "eqx1creator", "eqx1alice", 250_000)
            .expect("transfer should succeed");
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 750_000);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1alice"), 250_000);
    }

    #[test]
    fn test_blake3_domain_separated_asset_id() {
        let id1 = NativeTokenRegistry::compute_asset_id("creator_a", "TKN", 1);
        let id2 = NativeTokenRegistry::compute_asset_id("creator_a", "TKN", 2);
        let id3 = NativeTokenRegistry::compute_asset_id("creator_b", "TKN", 1);

        // All IDs must have eqx_asset_ prefix
        assert!(id1.starts_with("eqx_asset_"));
        // Different nonce => different IDs
        assert_ne!(id1, id2);
        // Different creator => different IDs
        assert_ne!(id1, id3);
        // IDs must be deterministic
        assert_eq!(id1, NativeTokenRegistry::compute_asset_id("creator_a", "TKN", 1));
    }

    #[test]
    fn test_atomic_disk_persistence_roundtrip() {
        let dir = std::env::temp_dir().join("eqx_token_persist_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("token_registry.json");

        let mut reg = NativeTokenRegistry::new();
        let meta = reg
            .deploy_token(
                "eqx1persist".to_string(),
                "Persist Coin".to_string(),
                "PRC".to_string(),
                8,
                999_999,
                42,
            )
            .expect("deploy");
        reg.transfer(&meta.asset_id, "eqx1persist", "eqx1bob", 123)
            .expect("transfer");

        // Save atomically
        reg.save_to_disk(&path).expect("save_to_disk must succeed");
        assert!(path.exists());
        // .tmp must NOT exist after successful rename
        assert!(!path.with_extension("json.tmp").exists());

        // Load back
        let loaded = NativeTokenRegistry::load_from_disk(&path).expect("load_from_disk");
        assert_eq!(loaded.balance_of(&meta.asset_id, "eqx1persist"), 999_999 - 123);
        assert_eq!(loaded.balance_of(&meta.asset_id, "eqx1bob"), 123);
        assert!(loaded.assets.contains_key(&meta.asset_id));
        assert_eq!(loaded.ticker_index.get("PRC"), Some(&meta.asset_id));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_deterministic_balance_serialization() {
        let mut reg1 = NativeTokenRegistry::new();
        reg1.balances.insert(("asset_1".into(), "owner_z".into()), 100);
        reg1.balances.insert(("asset_1".into(), "owner_a".into()), 200);
        reg1.balances.insert(("asset_2".into(), "owner_m".into()), 300);

        let mut reg2 = NativeTokenRegistry::new();
        // Insert in reverse order
        reg2.balances.insert(("asset_2".into(), "owner_m".into()), 300);
        reg2.balances.insert(("asset_1".into(), "owner_a".into()), 200);
        reg2.balances.insert(("asset_1".into(), "owner_z".into()), 100);

        let json1 = serde_json::to_string(&reg1).unwrap();
        let json2 = serde_json::to_string(&reg2).unwrap();
        assert_eq!(json1, json2, "Serialization order must be 100% deterministic regardless of HashMap order");
    }

    #[test]
    fn test_token_registry_crash_recovery_from_backup() {
        let dir = std::env::temp_dir().join("eqx_token_crash_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("token_registry.json");

        let mut reg = NativeTokenRegistry::new();
        let meta = reg
            .deploy_token(
                "eqx1alice".to_string(),
                "Recovery Token".to_string(),
                "RCV".to_string(),
                6,
                500_000,
                10,
            )
            .expect("deploy");

        // Save first valid version
        reg.save_to_disk(&path).expect("save 1");

        // Transfer some tokens and save again (creates .bak of version 1)
        reg.transfer(&meta.asset_id, "eqx1alice", "eqx1bob", 50_000)
            .expect("transfer");
        reg.save_to_disk(&path).expect("save 2");

        let bak_path = NativeTokenRegistry::backup_path_for(&path);
        assert!(bak_path.exists(), ".bak must exist after second save");

        // Simulate power-loss crash: primary file corrupted to 0 bytes
        std::fs::write(&path, b"").unwrap();

        // Loading from disk must automatically recover from .bak
        let recovered = NativeTokenRegistry::load_from_disk(&path)
            .expect("Must recover from .bak on empty primary file");
        assert!(recovered.assets.contains_key(&meta.asset_id));
        assert_eq!(recovered.balance_of(&meta.asset_id, "eqx1alice"), 500_000);

        // Primary file should now be restored
        assert!(std::fs::metadata(&path).unwrap().len() > 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_token_reorg_rollback_and_checkpoint() {
        let mut reg = NativeTokenRegistry::new();
        let meta = reg
            .deploy_token(
                "eqx1creator".to_string(),
                "Reorg Token".to_string(),
                "RRG".to_string(),
                6,
                1_000_000,
                1,
            )
            .expect("deploy");

        let checkpoint = reg.create_checkpoint();

        // Block N: transfer from creator to charlie
        reg.transfer(&meta.asset_id, "eqx1creator", "eqx1charlie", 300_000)
            .expect("transfer");
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 700_000);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1charlie"), 300_000);

        // Reorg: rollback the transfer
        reg.undo_transfer(&meta.asset_id, "eqx1creator", "eqx1charlie", 300_000)
            .expect("undo transfer");
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 1_000_000);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1charlie"), 0);

        // Test checkpoint restoration
        reg.transfer(&meta.asset_id, "eqx1creator", "eqx1charlie", 500_000)
            .expect("transfer 2");
        reg.restore_checkpoint(checkpoint);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 1_000_000);
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1charlie"), 0);

        // Test undo deploy
        reg.undo_deploy(&meta.asset_id, "RRG", "eqx1creator")
            .expect("undo deploy");
        assert!(!reg.assets.contains_key(&meta.asset_id));
        assert!(!reg.ticker_index.contains_key("RRG"));
        assert_eq!(reg.balance_of(&meta.asset_id, "eqx1creator"), 0);
    }

    #[test]
    fn test_auth_nonce_order_persists_and_rebuilds_deterministically() {
        let dir = std::env::temp_dir().join("eqx_token_nonce_persist_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("token_registry.json");

        let mut reg = NativeTokenRegistry::new();
        assert!(reg.record_auth_nonce_with_cap("eqx1a", 10, 3));
        assert!(reg.record_auth_nonce_with_cap("eqx1b", 20, 3));
        assert!(reg.record_auth_nonce_with_cap("eqx1c", 30, 3));
        reg.save_to_disk(&path).expect("save");

        let mut loaded = NativeTokenRegistry::load_from_disk(&path).expect("load");
        assert_eq!(loaded.auth_nonce_order.len(), 3);
        assert_eq!(
            loaded.auth_nonce_order.front(),
            Some(&("eqx1a".to_string(), 10))
        );

        // Next nonce must evict only the oldest ("eqx1a", 10), keeping ("eqx1b", 20) & ("eqx1c", 30)
        assert!(loaded.record_auth_nonce_with_cap("eqx1d", 40, 3));
        assert_eq!(loaded.used_auth_nonces.len(), 3);
        assert!(!loaded.is_auth_nonce_used("eqx1a", 10));
        assert!(loaded.is_auth_nonce_used("eqx1b", 20));
        assert!(loaded.is_auth_nonce_used("eqx1c", 30));
        assert!(loaded.is_auth_nonce_used("eqx1d", 40));

        // Legacy snapshot missing `auth_nonce_order` must rebuild deterministically and remain bounded
        let legacy_json = serde_json::json!({
            "assets": {},
            "ticker_index": {},
            "balances": [],
            "used_auth_nonces": [["eqx1z", 1], ["eqx1a", 2], ["eqx1m", 3]]
        })
        .to_string();
        std::fs::write(&path, legacy_json).unwrap();
        let mut legacy_loaded = NativeTokenRegistry::load_from_disk(&path).expect("legacy load");
        assert_eq!(legacy_loaded.auth_nonce_order.len(), 3);
        assert!(legacy_loaded.record_auth_nonce_with_cap("eqx1n", 4, 3));
        assert_eq!(legacy_loaded.used_auth_nonces.len(), 3);
        assert!(!legacy_loaded.is_auth_nonce_used("eqx1a", 2));

        let _ = std::fs::remove_dir_all(&dir);
    }
}