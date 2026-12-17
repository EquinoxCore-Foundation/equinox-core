#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::address::hash160;
use crate::pq::{DOMAIN_SESSION_GRANT_V1, DOMAIN_X402_PAYMENT_V1};
use crate::signer::{verify_canonical, SecretSeed};
use crate::CryptoError;

/// Deterministic 24-hour window measured in blocks (86,400s / 15s target block spacing = 5,760 blocks/day).
pub const BLOCKS_PER_DAY: u64 = 5_760;
/// Fixed encoded byte length of `SessionKeyGrant`:
/// 32 (owner_pubkey) + 32 (agent_pubkey) + 16 (max_spend_per_day)
/// + 16 (total_spend_cap) + 8 (expires_at_height) + 8 (chain_id) + 64 (owner_signature).
pub const SESSION_GRANT_ENCODED_LEN: usize = 176;

/// Deterministic root-owner delegation grant allowing an AI agent to spend up to
/// capped daily and total amounts until `expires_at_height`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKeyGrant {
    pub owner_pubkey: [u8; 32],
    pub agent_pubkey: [u8; 32],
    pub max_spend_per_day: u128,
    pub total_spend_cap: u128,
    pub expires_at_height: u64,
    pub chain_id: u64,
    pub owner_signature: [u8; 64],
}

impl SessionKeyGrant {
    pub fn signing_payload(
        owner_pubkey: &[u8; 32],
        agent_pubkey: &[u8; 32],
        max_spend_per_day: u128,
        total_spend_cap: u128,
        expires_at_height: u64,
        chain_id: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(144);
        buf.extend_from_slice(DOMAIN_SESSION_GRANT_V1);
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(owner_pubkey);
        buf.extend_from_slice(agent_pubkey);
        buf.extend_from_slice(&max_spend_per_day.to_le_bytes());
        buf.extend_from_slice(&total_spend_cap.to_le_bytes());
        buf.extend_from_slice(&expires_at_height.to_le_bytes());
        buf
    }

    pub fn canonical_message(&self) -> Vec<u8> {
        Self::signing_payload(
            &self.owner_pubkey,
            &self.agent_pubkey,
            self.max_spend_per_day,
            self.total_spend_cap,
            self.expires_at_height,
            self.chain_id,
        )
    }

    pub fn sign_grant(
        owner_seed: &SecretSeed,
        agent_pubkey: [u8; 32],
        max_spend_per_day: u128,
        total_spend_cap: u128,
        expires_at_height: u64,
        chain_id: u64,
    ) -> Result<Self, String> {
        let owner_pubkey = owner_seed.public_key_bytes();
        Self::validate_bounds(
            &owner_pubkey,
            &agent_pubkey,
            max_spend_per_day,
            total_spend_cap,
            expires_at_height,
        )?;
        let msg = Self::signing_payload(
            &owner_pubkey,
            &agent_pubkey,
            max_spend_per_day,
            total_spend_cap,
            expires_at_height,
            chain_id,
        );
        let owner_signature = owner_seed.sign_domain(DOMAIN_SESSION_GRANT_V1, &msg);
        Ok(Self {
            owner_pubkey,
            agent_pubkey,
            max_spend_per_day,
            total_spend_cap,
            expires_at_height,
            chain_id,
            owner_signature,
        })
    }

    pub fn validate_bounds(
        owner_pubkey: &[u8; 32],
        agent_pubkey: &[u8; 32],
        max_spend_per_day: u128,
        total_spend_cap: u128,
        expires_at_height: u64,
    ) -> Result<(), String> {
        if owner_pubkey.iter().all(|&b| b == 0) {
            return Err("SessionKeyGrant owner_pubkey cannot be zero".to_string());
        }
        if agent_pubkey.iter().all(|&b| b == 0) {
            return Err("SessionKeyGrant agent_pubkey cannot be zero".to_string());
        }
        if max_spend_per_day == 0 {
            return Err("SessionKeyGrant max_spend_per_day must be > 0".to_string());
        }
        if total_spend_cap < max_spend_per_day {
            return Err(
                "SessionKeyGrant total_spend_cap must be >= max_spend_per_day".to_string(),
            );
        }
        if expires_at_height == 0 {
            return Err("SessionKeyGrant expires_at_height must be > 0".to_string());
        }
        Ok(())
    }

    pub fn verify_owner_authorization(&self, expected_chain_id: u64) -> Result<(), String> {
        if self.chain_id != expected_chain_id {
            return Err(format!(
                "SessionKeyGrant chain_id mismatch: expected {}, got {}",
                expected_chain_id, self.chain_id
            ));
        }
        Self::validate_bounds(
            &self.owner_pubkey,
            &self.agent_pubkey,
            self.max_spend_per_day,
            self.total_spend_cap,
            self.expires_at_height,
        )?;
        let msg = self.canonical_message();
        verify_canonical(
            &self.owner_pubkey,
            DOMAIN_SESSION_GRANT_V1,
            &msg,
            &self.owner_signature,
        )
        .map_err(|_| "SessionKeyGrant owner signature verification failed".to_string())
    }

    pub fn session_id(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"EQX_SESSION_ID_V1");
        h.update(&self.encode_bytes());
        h.finalize().into()
    }

    pub fn owner_hash160(&self) -> [u8; 20] {
        hash160(&self.owner_pubkey)
    }

    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(SESSION_GRANT_ENCODED_LEN);
        buf.extend_from_slice(&self.owner_pubkey);
        buf.extend_from_slice(&self.agent_pubkey);
        buf.extend_from_slice(&self.max_spend_per_day.to_le_bytes());
        buf.extend_from_slice(&self.total_spend_cap.to_le_bytes());
        buf.extend_from_slice(&self.expires_at_height.to_le_bytes());
        buf.extend_from_slice(&self.chain_id.to_le_bytes());
        buf.extend_from_slice(&self.owner_signature);
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<(Self, usize), String> {
        if raw.len() < SESSION_GRANT_ENCODED_LEN {
            return Err("Truncated SessionKeyGrant bytes".to_string());
        }
        let owner_pubkey: [u8; 32] = raw[0..32].try_into().unwrap();
        let agent_pubkey: [u8; 32] = raw[32..64].try_into().unwrap();
        let max_spend_per_day = u128::from_le_bytes(raw[64..80].try_into().unwrap());
        let total_spend_cap = u128::from_le_bytes(raw[80..96].try_into().unwrap());
        let expires_at_height = u64::from_le_bytes(raw[96..104].try_into().unwrap());
        let chain_id = u64::from_le_bytes(raw[104..112].try_into().unwrap());
        let owner_signature: [u8; 64] = raw[112..176].try_into().unwrap();
        Ok((
            Self {
                owner_pubkey,
                agent_pubkey,
                max_spend_per_day,
                total_spend_cap,
                expires_at_height,
                chain_id,
                owner_signature,
            },
            SESSION_GRANT_ENCODED_LEN,
        ))
    }
}

/// On-chain tracked spend state for an authorized `SessionKeyGrant`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKeyRecord {
    pub grant: SessionKeyGrant,
    pub spent_today: u128,
    pub current_day_index: u64,
    pub total_spent: u128,
    pub created_at_height: u64,
}

impl SessionKeyRecord {
    pub fn effective_spent_today(&self, eval_height: u64) -> u128 {
        let day_idx = eval_height / BLOCKS_PER_DAY;
        if day_idx <= self.current_day_index {
            self.spent_today
        } else {
            0
        }
    }
}

/// Deterministic chain-state registry & spend cap enforcer for AI agent session keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionSpendTracker {
    pub grants: BTreeMap<[u8; 32], SessionKeyRecord>,
}

impl SessionSpendTracker {
    pub fn new() -> Self {
        Self {
            grants: BTreeMap::new(),
        }
    }

    pub fn get(&self, session_id: &[u8; 32]) -> Option<&SessionKeyRecord> {
        self.grants.get(session_id)
    }

    pub fn register_grant(
        &mut self,
        grant: SessionKeyGrant,
        current_height: u64,
        expected_chain_id: u64,
    ) -> Result<[u8; 32], String> {
        grant.verify_owner_authorization(expected_chain_id)?;
        if current_height >= grant.expires_at_height {
            return Err(format!(
                "SessionKeyGrant is already expired at height {} (expires_at_height: {})",
                current_height, grant.expires_at_height
            ));
        }
        let sid = grant.session_id();
        self.grants.entry(sid).or_insert(SessionKeyRecord {
            grant,
            spent_today: 0,
            current_day_index: current_height / BLOCKS_PER_DAY,
            total_spent: 0,
            created_at_height: current_height,
        });
        Ok(sid)
    }

    pub fn preview_spend_by_id(
        &self,
        session_id: &[u8; 32],
        spend_amount: u128,
        eval_height: u64,
    ) -> Result<(u128, u128), String> {
        let rec = self
            .grants
            .get(session_id)
            .ok_or_else(|| "Unknown or unregistered SessionKeyGrant".to_string())?;
        Self::check_record_caps(rec, spend_amount, eval_height)
    }

    pub fn preview_spend_for_grant(
        &self,
        grant: &SessionKeyGrant,
        spend_amount: u128,
        eval_height: u64,
        expected_chain_id: u64,
    ) -> Result<(u128, u128), String> {
        grant.verify_owner_authorization(expected_chain_id)?;
        let sid = grant.session_id();
        if let Some(rec) = self.grants.get(&sid) {
            Self::check_record_caps(rec, spend_amount, eval_height)
        } else {
            let temp = SessionKeyRecord {
                grant: grant.clone(),
                spent_today: 0,
                current_day_index: eval_height / BLOCKS_PER_DAY,
                total_spent: 0,
                created_at_height: eval_height,
            };
            Self::check_record_caps(&temp, spend_amount, eval_height)
        }
    }

    pub fn record_spend(
        &mut self,
        grant: &SessionKeyGrant,
        spend_amount: u128,
        eval_height: u64,
        expected_chain_id: u64,
    ) -> Result<(u128, u128), String> {
        grant.verify_owner_authorization(expected_chain_id)?;
        let sid = grant.session_id();
        let day_idx = eval_height / BLOCKS_PER_DAY;
        let rec = self.grants.entry(sid).or_insert_with(|| SessionKeyRecord {
            grant: grant.clone(),
            spent_today: 0,
            current_day_index: day_idx,
            total_spent: 0,
            created_at_height: eval_height,
        });
        let (remaining_today, remaining_total) =
            Self::check_record_caps(rec, spend_amount, eval_height)?;
        if day_idx > rec.current_day_index {
            rec.current_day_index = day_idx;
            rec.spent_today = 0;
        }
        rec.spent_today = rec
            .spent_today
            .checked_add(spend_amount)
            .ok_or_else(|| "Session daily spend overflow".to_string())?;
        rec.total_spent = rec
            .total_spent
            .checked_add(spend_amount)
            .ok_or_else(|| "Session total spend overflow".to_string())?;
        Ok((remaining_today, remaining_total))
    }

    pub fn record_spend_by_id(
        &mut self,
        session_id: &[u8; 32],
        spend_amount: u128,
        eval_height: u64,
    ) -> Result<(u128, u128), String> {
        let rec = self
            .grants
            .get_mut(session_id)
            .ok_or_else(|| "Unknown or unregistered SessionKeyGrant".to_string())?;
        let (remaining_today, remaining_total) =
            Self::check_record_caps(rec, spend_amount, eval_height)?;
        let day_idx = eval_height / BLOCKS_PER_DAY;
        if day_idx > rec.current_day_index {
            rec.current_day_index = day_idx;
            rec.spent_today = 0;
        }
        rec.spent_today = rec
            .spent_today
            .checked_add(spend_amount)
            .ok_or_else(|| "Session daily spend overflow".to_string())?;
        rec.total_spent = rec
            .total_spent
            .checked_add(spend_amount)
            .ok_or_else(|| "Session total spend overflow".to_string())?;
        Ok((remaining_today, remaining_total))
    }

    fn check_record_caps(
        rec: &SessionKeyRecord,
        spend_amount: u128,
        eval_height: u64,
    ) -> Result<(u128, u128), String> {
        if eval_height >= rec.grant.expires_at_height {
            return Err(format!(
                "Session key expired at height {} (expires_at_height: {})",
                eval_height, rec.grant.expires_at_height
            ));
        }
        let day_idx = eval_height / BLOCKS_PER_DAY;
        if day_idx < rec.current_day_index {
            return Err(format!(
                "Non-monotonic session eval_height {} (day {} < recorded day {})",
                eval_height, day_idx, rec.current_day_index
            ));
        }
        let prior_today = rec.effective_spent_today(eval_height);
        let next_today = prior_today
            .checked_add(spend_amount)
            .ok_or_else(|| "Session daily spend overflow".to_string())?;
        if next_today > rec.grant.max_spend_per_day {
            return Err(format!(
                "Session key daily spend limit exceeded: attempted {}, cap {}",
                next_today, rec.grant.max_spend_per_day
            ));
        }
        let next_total = rec
            .total_spent
            .checked_add(spend_amount)
            .ok_or_else(|| "Session total spend overflow".to_string())?;
        if next_total > rec.grant.total_spend_cap {
            return Err(format!(
                "Session key total spend cap exceeded: attempted {}, cap {}",
                next_total, rec.grant.total_spend_cap
            ));
        }
        Ok((
            rec.grant.max_spend_per_day.saturating_sub(next_today),
            rec.grant.total_spend_cap.saturating_sub(next_total),
        ))
    }

    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(8 + self.grants.len() * (SESSION_GRANT_ENCODED_LEN + 48));
        buf.extend_from_slice(b"EQXSESS1");
        buf.extend_from_slice(&(self.grants.len() as u32).to_le_bytes());
        for rec in self.grants.values() {
            buf.extend_from_slice(&rec.grant.encode_bytes());
            buf.extend_from_slice(&rec.spent_today.to_le_bytes());
            buf.extend_from_slice(&rec.current_day_index.to_le_bytes());
            buf.extend_from_slice(&rec.total_spent.to_le_bytes());
            buf.extend_from_slice(&rec.created_at_height.to_le_bytes());
        }
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 12 || &raw[0..8] != b"EQXSESS1" {
            return Err("Invalid SessionSpendTracker snapshot header".to_string());
        }
        let count = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
        let rec_len = SESSION_GRANT_ENCODED_LEN + 48;
        let expected_len = 12usize
            .checked_add(count.checked_mul(rec_len).ok_or("Session snapshot size overflow")?)
            .ok_or("Session snapshot size overflow")?;
        if raw.len() != expected_len {
            return Err("Corrupt SessionSpendTracker snapshot length".to_string());
        }
        let mut grants = BTreeMap::new();
        let mut off = 12usize;
        for _ in 0..count {
            let (grant, used) = SessionKeyGrant::decode_bytes(&raw[off..])?;
            off += used;
            let spent_today = u128::from_le_bytes(raw[off..off + 16].try_into().unwrap());
            let current_day_index = u64::from_le_bytes(raw[off + 16..off + 24].try_into().unwrap());
            let total_spent = u128::from_le_bytes(raw[off + 24..off + 40].try_into().unwrap());
            let created_at_height = u64::from_le_bytes(raw[off + 40..off + 48].try_into().unwrap());
            off += 48;
            let sid = grant.session_id();
            grants.insert(
                sid,
                SessionKeyRecord {
                    grant,
                    spent_today,
                    current_day_index,
                    total_spent,
                    created_at_height,
                },
            );
        }
        Ok(Self { grants })
    }
}

/// Canonical micro-payment signing message for HTTP x402 API authorization.
pub fn x402_payment_payload(
    chain_id: u64,
    session_id: &[u8; 32],
    recipient_h160: &[u8; 20],
    amount_atomic: u128,
    nonce: &str,
    resource: &str,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(96 + nonce.len() + resource.len());
    buf.extend_from_slice(DOMAIN_X402_PAYMENT_V1);
    buf.extend_from_slice(&chain_id.to_le_bytes());
    buf.extend_from_slice(session_id);
    buf.extend_from_slice(recipient_h160);
    buf.extend_from_slice(&amount_atomic.to_le_bytes());
    buf.extend_from_slice(&(nonce.len() as u32).to_le_bytes());
    buf.extend_from_slice(nonce.as_bytes());
    buf.extend_from_slice(&(resource.len() as u32).to_le_bytes());
    buf.extend_from_slice(resource.as_bytes());
    buf
}

pub fn sign_x402_agent_payment(
    agent_seed: &SecretSeed,
    chain_id: u64,
    session_id: &[u8; 32],
    recipient_h160: &[u8; 20],
    amount_atomic: u128,
    nonce: &str,
    resource: &str,
) -> [u8; 64] {
    let msg = x402_payment_payload(
        chain_id,
        session_id,
        recipient_h160,
        amount_atomic,
        nonce,
        resource,
    );
    agent_seed.sign_domain(DOMAIN_X402_PAYMENT_V1, &msg)
}

pub fn verify_x402_agent_payment(
    agent_pubkey: &[u8; 32],
    chain_id: u64,
    session_id: &[u8; 32],
    recipient_h160: &[u8; 20],
    amount_atomic: u128,
    nonce: &str,
    resource: &str,
    signature: &[u8; 64],
) -> Result<(), CryptoError> {
    let msg = x402_payment_payload(
        chain_id,
        session_id,
        recipient_h160,
        amount_atomic,
        nonce,
        resource,
    );
    verify_canonical(agent_pubkey, DOMAIN_X402_PAYMENT_V1, &msg, signature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_tracker_rejects_non_monotonic_day_regression_and_roundtrips() {
        let owner = SecretSeed::generate();
        let agent = SecretSeed::generate();
        let grant = SessionKeyGrant::sign_grant(
            &owner,
            agent.public_key_bytes(),
            1_000,
            5_000,
            100_000,
            9333,
        )
        .unwrap();
        let mut tracker = SessionSpendTracker::default();
        tracker.record_spend(&grant, 600, 10_000, 9333).unwrap();

        // Evaluating at an earlier day index must fail rather than resetting daily spend.
        let reg = tracker.record_spend(&grant, 500, 100, 9333);
        assert!(reg.is_err());

        let encoded = tracker.encode_bytes();
        let mut decoded = SessionSpendTracker::decode_bytes(&encoded).expect("decode snapshot");
        let rem = decoded
            .record_spend(&grant, 500, 10_001, 9333)
            .expect_err("daily cap still enforced across snapshot restore");
        assert!(rem.contains("daily spend limit"));
    }
}
