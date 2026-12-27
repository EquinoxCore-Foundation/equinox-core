// File: src/consensus/validator.rs
#![forbid(unsafe_code)]

use crate::config::{
    calculate_capped_block_reward, NetworkConfig, DAA_AVERAGING_WINDOW, MAX_SUPPLY,
    OWNER_TIER1_UNLOCKED_AMOUNT, OWNER_TIER1_UNLOCK_HEIGHT, OWNER_TIER2_LOCKED_AMOUNT,
    OWNER_TIER2_UNLOCK_HEIGHT, OWNER_TIER3_YEAR4_AMOUNT, OWNER_TIER3_YEAR4_UNLOCK_HEIGHT,
    OWNER_TIER3_YEAR5_AMOUNT, OWNER_TIER3_YEAR5_UNLOCK_HEIGHT, PREMINE_ECOSYSTEM_RESERVE,
    PREMINE_EXCHANGE_LIQUIDITY, PREMINE_MARKETING_AND_DEV, PREMINE_SUPPLY,
};
use crate::consensus::pow::ProofOfWorkEngine;
use crate::consensus::tokenomics::TokenomicsEngine;
use crate::crypto::hash::{constant_time_eq, hash160, Hash256, ZERO_HASH};
use crate::crypto::pq_shield::SessionSpendTracker;
use crate::primitives::block::{Block, BlockHeader};
use crate::primitives::transaction::{HybridProofV3, HybridTransactionV3, ScriptVersion, TxOutput};
use crate::wallet::address::decode_address_payload;
use crate::state::outpoint::OutPoint;
use crate::state::utxo_set::UtxoSet;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

/// চেইন রিঅর্গ (Reorg) হলে ব্লকের সমস্ত UTXO ও Key-Image পরিবর্তন পূর্বাবস্থায় ফিরিয়ে নেওয়ার আনডু রেকর্ড
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockUndoData {
    pub block_height: u64,
    pub block_hash: Hash256,
    pub previous_total_supply_atomic: u64,
    pub spent_utxos: Vec<(OutPoint, TxOutput)>,
    pub created_outpoints: Vec<OutPoint>,
    pub added_key_images: Vec<Hash256>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockValidationOutcome {
    pub block_height: u64,
    pub block_hash: Hash256,
    pub total_inputs_atomic: u64,
    pub total_outputs_atomic: u64,
    pub total_fees_collected: u64,
    pub new_total_supply_atomic: u64,
    pub new_state_merkle_root: Hash256,
    pub undo_data: BlockUndoData,
}

pub struct ConsensusValidator;

impl ConsensusValidator {
    fn current_unix_timestamp() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1_729_468_800)
    }

    /// ব্লক যাচাই ও অ্যাটমিকভাবে UTXO লেজারে প্রয়োগ করে এবং রিঅর্গ রোলব্যাকের জন্য `BlockUndoData` তৈরি করে
    pub fn validate_and_apply_block(
        block: &Block,
        parent_header: Option<&BlockHeader>,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
        current_total_supply: u64,
    ) -> Result<BlockValidationOutcome, String> {
        Self::validate_and_apply_block_internal(
            block,
            parent_header,
            None,
            &[],
            Self::current_unix_timestamp(),
            utxo_set,
            spent_key_images,
            current_total_supply,
            None,
        )
    }

    /// Validates and applies a block while enforcing `NetworkConfig` chain_id and address isolation.
    pub fn validate_and_apply_block_for_network(
        block: &Block,
        parent_header: Option<&BlockHeader>,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
        current_total_supply: u64,
        config: &NetworkConfig,
    ) -> Result<BlockValidationOutcome, String> {
        Self::validate_and_apply_block_internal(
            block,
            parent_header,
            None,
            &[],
            Self::current_unix_timestamp(),
            utxo_set,
            spent_key_images,
            current_total_supply,
            Some(config),
        )
    }

    /// Full consensus validation with explicit ASERT window anchor, MTP-11 recent headers, and wall-clock time.
    #[allow(clippy::too_many_arguments)]
    pub fn validate_and_apply_block_with_context(
        block: &Block,
        parent_header: Option<&BlockHeader>,
        difficulty_anchor: Option<&BlockHeader>,
        recent_headers: &[BlockHeader],
        current_network_time: u64,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
        current_total_supply: u64,
        network_config: Option<&NetworkConfig>,
    ) -> Result<BlockValidationOutcome, String> {
        Self::validate_and_apply_block_internal(
            block,
            parent_header,
            difficulty_anchor,
            recent_headers,
            current_network_time,
            utxo_set,
            spent_key_images,
            current_total_supply,
            network_config,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_and_apply_block_internal(
        block: &Block,
        parent_header: Option<&BlockHeader>,
        difficulty_anchor: Option<&BlockHeader>,
        recent_headers: &[BlockHeader],
        current_network_time: u64,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
        current_total_supply: u64,
        network_config: Option<&NetworkConfig>,
    ) -> Result<BlockValidationOutcome, String> {
        block.verify_structural_integrity()?;
        let height = block.header.height;

        match parent_header {
            None => {
                if height != 0 || !constant_time_eq(&block.header.prev_block_hash, &ZERO_HASH) {
                    return Err(
                        "Genesis block must have height 0 and zero prev_block_hash".to_string(),
                    );
                }
                if let Some(cfg) = network_config {
                    if block.header.difficulty_target != cfg.initial_difficulty_bits {
                        return Err(format!(
                            "Genesis block difficulty mismatch: expected {}, got {}",
                            cfg.initial_difficulty_bits, block.header.difficulty_target
                        ));
                    }
                }
                ProofOfWorkEngine::validate_block_timestamp(
                    block.header.timestamp,
                    &[],
                    current_network_time,
                )?;
            }
            Some(parent) => {
                let expected_h = parent
                    .height
                    .checked_add(1)
                    .ok_or_else(|| "Block height overflow".to_string())?;
                if height != expected_h {
                    return Err(format!(
                        "Non-sequential block height: parent #{}, block #{}",
                        parent.height, height
                    ));
                }
                if !constant_time_eq(&block.header.prev_block_hash, &parent.hash()) {
                    return Err("Block prev_block_hash does not match parent hash".to_string());
                }
                if block.header.timestamp < parent.timestamp {
                    return Err("Block timestamp is earlier than parent timestamp".to_string());
                }

                let expected_anchor_height = height.saturating_sub(DAA_AVERAGING_WINDOW);
                let effective_anchor = match difficulty_anchor {
                    Some(anchor) => {
                        if anchor.height != expected_anchor_height {
                            return Err(format!(
                                "Invalid difficulty anchor height: expected #{}, got #{}",
                                expected_anchor_height, anchor.height
                            ));
                        }
                        anchor
                    }
                    None => {
                        if expected_anchor_height == parent.height {
                            parent
                        } else {
                            return Err(format!(
                                "Missing difficulty anchor header at height #{} for block #{}",
                                expected_anchor_height, height
                            ));
                        }
                    }
                };
                let expected_difficulty =
                    ProofOfWorkEngine::calculate_next_difficulty(parent, Some(effective_anchor));
                if block.header.difficulty_target != expected_difficulty {
                    return Err(format!(
                        "Unexpected block difficulty target: expected {}, got {}",
                        expected_difficulty, block.header.difficulty_target
                    ));
                }

                let fallback_recent;
                let effective_recent = if recent_headers.is_empty() {
                    fallback_recent = [parent.clone()];
                    &fallback_recent[..]
                } else {
                    recent_headers
                };
                ProofOfWorkEngine::validate_block_timestamp(
                    block.header.timestamp,
                    effective_recent,
                    current_network_time,
                )?;
            }
        }

        let mut staged_utxos = utxo_set.clone();
        let mut staged_key_images = spent_key_images.clone();

        let mut block_inputs_sum: u64 = 0;
        let mut block_outputs_sum: u64 = 0;
        let mut total_fees_collected: u64 = 0;

        let mut undo_spent_utxos: Vec<(OutPoint, TxOutput)> = Vec::new();
        let mut undo_created_outpoints: Vec<OutPoint> = Vec::new();
        let mut undo_added_key_images: Vec<Hash256> = Vec::new();

        for (tx_idx, tx) in block.transactions.iter().enumerate() {
            if let Some(cfg) = network_config {
                if tx.chain_id != cfg.chain_id {
                    return Err(format!(
                        "Cross-network replay rejected on tx #{}: expected chain_id {}, got {}",
                        tx_idx, cfg.chain_id, tx.chain_id
                    ));
                }
            }
            let tx_out_sum =
                tx.total_output_amount_for_network(network_config.map(|c| c.network))?;

            if tx_idx == 0 {
                if !tx.is_coinbase() || tx.fee != 0 {
                    return Err(
                        "First transaction must be a valid coinbase with zero fee".to_string(),
                    );
                }
                if tx.block_height != Some(height) {
                    return Err(format!(
                        "Coinbase block_height commitment mismatch: expected Some({}), got {:?}",
                        height, tx.block_height
                    ));
                }
            } else {
                if tx.is_coinbase() {
                    return Err(format!("Unexpected coinbase at transaction index #{}", tx_idx));
                }
                if tx.block_height.is_some() {
                    return Err(format!(
                        "Non-coinbase transaction #{} must not set block_height",
                        tx_idx
                    ));
                }
                let sig_valid = match network_config {
                    Some(cfg) => tx.verify_signatures_for_chain(cfg.chain_id),
                    None => tx.verify_signatures(),
                };
                if !sig_valid {
                    return Err(format!(
                        "Ed25519 signature verification failed on transaction #{}",
                        tx_idx
                    ));
                }

                let mut tx_in_sum: u64 = 0;
                for inp in &tx.inputs {
                    let ki = inp.key_image();
                    if staged_key_images.contains(&ki) {
                        return Err(format!(
                            "Double-spend prevented: Key-Image already spent in tx #{}",
                            tx_idx
                        ));
                    }

                    let prev_utxo = staged_utxos
                        .verify_utxo_spendable_for_script(
                            &inp.prev_out,
                            &inp.public_key,
                            height,
                            ScriptVersion::V1Ed25519,
                        )?
                        .clone();

                    staged_utxos.remove_utxo(&inp.prev_out);
                    staged_key_images.insert(ki);

                    undo_spent_utxos.push((inp.prev_out.clone(), prev_utxo.clone()));
                    undo_added_key_images.push(ki);

                    tx_in_sum = tx_in_sum
                        .checked_add(prev_utxo.amount)
                        .ok_or_else(|| "Transaction input sum overflow".to_string())?;
                }

                let required_tx_in = tx_out_sum
                    .checked_add(tx.fee)
                    .ok_or_else(|| "Transaction output + fee overflow".to_string())?;

                if tx_in_sum != required_tx_in {
                    return Err(format!(
                        "Conservation of value violated in tx #{}: inputs ({}) != outputs + fee ({})",
                        tx_idx, tx_in_sum, required_tx_in
                    ));
                }

                block_inputs_sum = block_inputs_sum
                    .checked_add(tx_in_sum)
                    .ok_or_else(|| "Block input sum overflow".to_string())?;
                total_fees_collected = total_fees_collected
                    .checked_add(tx.fee)
                    .ok_or_else(|| "Block fee sum overflow".to_string())?;
            }

            let txid = tx.txid();
            for (vout_idx, output) in tx.outputs.iter().enumerate() {
                let outpoint = OutPoint::new(txid, vout_idx as u32);
                if staged_utxos.get_utxo(&outpoint).is_some() {
                    return Err("Duplicate OutPoint collision in UTXO set".to_string());
                }
                staged_utxos.add_utxo_checked(outpoint.clone(), output.clone())?;
                undo_created_outpoints.push(outpoint);
            }

            block_outputs_sum = block_outputs_sum
                .checked_add(tx_out_sum)
                .ok_or_else(|| "Block output sum overflow".to_string())?;
        }

        let allowed_subsidy = if height == 0 {
            if current_total_supply != 0 {
                return Err("Supply prior to genesis must be 0".to_string());
            }
            PREMINE_SUPPLY
        } else {
            calculate_capped_block_reward(height, current_total_supply)
        };

        let coinbase_out_sum = block.transactions[0].total_output_amount()?;
        let max_allowed_coinbase = allowed_subsidy
            .checked_add(total_fees_collected)
            .ok_or_else(|| "Coinbase subsidy + fees overflow".to_string())?;

        if height == 0 {
            if coinbase_out_sum != PREMINE_SUPPLY {
                return Err(format!(
                    "Genesis coinbase output ({}) must equal PREMINE_SUPPLY ({})",
                    coinbase_out_sum, PREMINE_SUPPLY
                ));
            }

            let mut actual_vesting: Vec<(u64, u64)> = block.transactions[0]
                .outputs
                .iter()
                .map(|out| (out.amount, out.unlock_height))
                .collect();
            actual_vesting.sort_unstable();

            let mut expected_vesting = vec![
                (PREMINE_EXCHANGE_LIQUIDITY, 0),
                (PREMINE_MARKETING_AND_DEV, 0),
                (PREMINE_ECOSYSTEM_RESERVE, 0),
                (OWNER_TIER1_UNLOCKED_AMOUNT, OWNER_TIER1_UNLOCK_HEIGHT),
                (OWNER_TIER2_LOCKED_AMOUNT, OWNER_TIER2_UNLOCK_HEIGHT),
                (OWNER_TIER3_YEAR4_AMOUNT, OWNER_TIER3_YEAR4_UNLOCK_HEIGHT),
                (OWNER_TIER3_YEAR5_AMOUNT, OWNER_TIER3_YEAR5_UNLOCK_HEIGHT),
            ];
            expected_vesting.sort_unstable();

            if actual_vesting != expected_vesting {
                return Err(
                    "Genesis block does not match the required premine amount and vesting schedule"
                        .to_string(),
                );
            }
        }
        if coinbase_out_sum > max_allowed_coinbase {
            return Err(format!(
                "Invalid coinbase output ({}) > allowed subsidy + fees ({})",
                coinbase_out_sum, max_allowed_coinbase
            ));
        }

        if block_inputs_sum > MAX_SUPPLY || block_outputs_sum > MAX_SUPPLY {
            return Err("Block inputs or outputs exceed 21M MAX_SUPPLY".to_string());
        }

        let verified_new_supply = TokenomicsEngine::verify_block_conservation_of_value(
            current_total_supply,
            block_inputs_sum,
            block_outputs_sum,
            allowed_subsidy,
        )?;

        let ledger_supply_check = staged_utxos.verify_supply_invariant()?;
        if ledger_supply_check != verified_new_supply {
            return Err("Staged UTXO set sum does not match verified total supply".to_string());
        }

        let new_state_merkle_root = staged_utxos.compute_state_root();
        if !constant_time_eq(&block.header.utxo_root, &new_state_merkle_root) {
            return Err(
                "Block header utxo_root commitment does not match deterministic post-block UTXO state root"
                    .to_string(),
            );
        }
        let block_hash = block.hash();

        *utxo_set = staged_utxos;
        *spent_key_images = staged_key_images;

        Ok(BlockValidationOutcome {
            block_height: height,
            block_hash,
            total_inputs_atomic: block_inputs_sum,
            total_outputs_atomic: block_outputs_sum,
            total_fees_collected,
            new_total_supply_atomic: verified_new_supply,
            new_state_merkle_root,
            undo_data: BlockUndoData {
                block_height: height,
                block_hash,
                previous_total_supply_atomic: current_total_supply,
                spent_utxos: undo_spent_utxos,
                created_outpoints: undo_created_outpoints,
                added_key_images: undo_added_key_images,
            },
        })
    }

    /// চেইন রিঅর্গ (Reorg) হলে একটি ব্লকের সমস্ত UTXO ও Key-Image অ্যাটমিকভাবে রোলব্যাক করে পূর্বের স্টেটে ফিরিয়ে নেয়
    pub fn rollback_block(
        undo: &BlockUndoData,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
    ) -> Result<u64, String> {
        let mut staged_utxos = utxo_set.clone();
        let mut staged_key_images = spent_key_images.clone();

        // 1. Restore spent UTXOs first so intermediate chained UTXOs within the block are restored
        for (spent_op, spent_out) in undo.spent_utxos.iter().rev() {
            staged_utxos.add_utxo_checked(spent_op.clone(), spent_out.clone())?;
        }

        // 2. Remove created UTXOs
        for created_op in undo.created_outpoints.iter().rev() {
            if staged_utxos.remove_utxo(created_op).is_none() {
                return Err("Rollback failed: expected created UTXO not found".to_string());
            }
        }

        // 3. Remove spent key images
        for ki in &undo.added_key_images {
            if !staged_key_images.remove(ki) {
                return Err("Rollback failed: expected Key-Image not found".to_string());
            }
        }

        let restored_supply = staged_utxos.verify_supply_invariant()?;
        if restored_supply != undo.previous_total_supply_atomic {
            return Err("Rollback supply invariant mismatch".to_string());
        }

        *utxo_set = staged_utxos;
        *spent_key_images = staged_key_images;
        Ok(restored_supply)
    }

    /// Validates and atomically applies a Post-Quantum Hybrid Transaction v3 while enforcing
    /// BOTH Ed25519 + ML-DSA-44 signatures, session spend caps / expiry, and the 21M MAX_SUPPLY invariant.
    pub fn apply_v3_hybrid_transaction(
        tx: &HybridTransactionV3,
        eval_height: u64,
        utxo_set: &mut UtxoSet,
        spent_key_images: &mut HashSet<Hash256>,
        session_tracker: &mut SessionSpendTracker,
        current_total_supply: u64,
        network_config: Option<&NetworkConfig>,
    ) -> Result<Hash256, String> {
        let expected_chain_id = network_config.map(|c| c.chain_id).unwrap_or(tx.chain_id);
        tx.verify_signatures_for_chain(expected_chain_id)?;
        let tx_out_sum =
            tx.total_output_amount_for_network(network_config.map(|c| c.network))?;

        let mut staged_utxos = utxo_set.clone();
        let mut staged_key_images = spent_key_images.clone();
        let mut staged_sessions = session_tracker.clone();

        let mut tx_in_sum: u64 = 0;
        let mut session_in_sum: u64 = 0;
        let mut active_grant: Option<crate::crypto::pq_shield::SessionKeyGrant> = None;

        for inp in &tx.inputs {
            let ki = inp.key_image();
            if staged_key_images.contains(&ki) {
                return Err("Double-spend prevented: Key-Image already spent".to_string());
            }
            let owner_pk = inp.owner_ed25519_pubkey();
            let prev_utxo = staged_utxos
                .verify_utxo_spendable(&inp.prev_out, &owner_pk, eval_height)?
                .clone();
            staged_utxos.remove_utxo(&inp.prev_out);
            staged_key_images.insert(ki);
            tx_in_sum = tx_in_sum
                .checked_add(prev_utxo.amount)
                .ok_or_else(|| "Transaction input sum overflow".to_string())?;
            if let HybridProofV3::SessionSpend { grant, .. } = &inp.proof {
                let sid = grant.session_id();
                if let Some(ref existing) = active_grant {
                    if existing.session_id() != sid {
                        return Err(
                            "Multiple distinct SessionKeyGrants in one tx are not permitted"
                                .to_string(),
                        );
                    }
                } else {
                    active_grant = Some(grant.clone());
                }
                session_in_sum = session_in_sum.saturating_add(prev_utxo.amount);
            }
        }

        let required_in = tx_out_sum
            .checked_add(tx.fee)
            .ok_or_else(|| "Output + fee overflow".to_string())?;
        if tx_in_sum != required_in {
            return Err("Conservation of value violated in v3 hybrid transaction".to_string());
        }

        if let Some(grant) = active_grant {
            let owner_h160 = hash160(&grant.owner_pubkey);
            let owner_change: u64 = tx
                .outputs
                .iter()
                .filter(|o| {
                    decode_address_payload(&o.recipient_address)
                        .map(|(_, h)| h == owner_h160)
                        .unwrap_or(false)
                })
                .map(|o| o.amount)
                .fold(0u64, |acc, v| acc.saturating_add(v));
            let net_spend = session_in_sum.saturating_sub(owner_change);
            staged_sessions.record_spend(&grant, net_spend, eval_height, expected_chain_id)?;
        }

        let txid = tx.txid();
        for (vout_idx, output) in tx.outputs.iter().enumerate() {
            let outpoint = OutPoint::new(txid, vout_idx as u32);
            staged_utxos.add_utxo_checked(outpoint, output.clone())?;
        }

        let ledger_supply = staged_utxos.verify_supply_invariant()?;
        if ledger_supply > MAX_SUPPLY || ledger_supply > current_total_supply {
            return Err("21M MAX_SUPPLY invariant violated by v3 transaction".to_string());
        }

        *utxo_set = staged_utxos;
        *spent_key_images = staged_key_images;
        *session_tracker = staged_sessions;
        Ok(txid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::COIN;
    use crate::crypto::keys::KeyPair;
    use crate::primitives::transaction::{Transaction, TxInput, TxOutput};
    use crate::wallet::address::pubkey_to_address;

    #[test]
    fn test_block_validation_and_atomic_reorg_utxo_rollback() {
        let kp_owner = KeyPair::generate();
        let kp_receiver = KeyPair::generate();
        let kp_miner = KeyPair::generate();

        let owner_addr = pubkey_to_address(&kp_owner.public_key());
        let receiver_addr = pubkey_to_address(&kp_receiver.public_key());
        let miner_addr = pubkey_to_address(&kp_miner.public_key());

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let mut genesis = Block::genesis(&owner_addr, &miner_addr, &miner_addr, &miner_addr);
        genesis.mine(Some(50_000));

        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();
        let gen_state_root = utxo_set.compute_state_root();
        let owner_outpoint = OutPoint::new(genesis.transactions[0].txid(), 3);

        // Apply Block #1 spending owner's UTXO
        let mut tx1 = Transaction::new(
            vec![TxInput::new(owner_outpoint, kp_owner.public_key())],
            vec![
                TxOutput::new(50_000 * COIN, receiver_addr),
                TxOutput::new(150_000 * COIN - 20_000, owner_addr),
            ],
            genesis.header.timestamp + 15,
            20_000,
        );
        tx1.sign_input(0, &kp_owner).unwrap();

        let cb1 = Transaction::new_coinbase(1, miner_addr, 20_000, genesis.header.timestamp + 15);
        let mut blk1 = Block::new(
            1,
            genesis.hash(),
            vec![cb1, tx1],
            genesis.header.difficulty_target,
            genesis.header.timestamp + 15,
        );
        blk1.header.utxo_root = blk1.compute_post_block_utxo_root(&utxo_set).unwrap();
        blk1.mine(Some(50_000));

        let b1_out = ConsensusValidator::validate_and_apply_block(
            &blk1,
            Some(&genesis.header),
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
        )
        .unwrap();
        assert_ne!(utxo_set.compute_state_root(), gen_state_root);

        // Rollback Block #1 and verify state root & supply return bit-for-bit to Genesis state
        let restored_supply = ConsensusValidator::rollback_block(
            &b1_out.undo_data,
            &mut utxo_set,
            &mut spent_images,
        )
        .unwrap();
        assert_eq!(restored_supply, gen_out.new_total_supply_atomic);
        assert_eq!(utxo_set.compute_state_root(), gen_state_root);
        assert!(spent_images.is_empty());
    }

    #[test]
    fn test_genesis_timelock_bypass_rejected() {
        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());

        let mut fake_genesis = Block::genesis(&addr, &addr, &addr, &addr);
        // Keep the 2M amount and output count, but remove the five-year lock.
        fake_genesis.transactions[0].outputs[6].unlock_height = 0;
        fake_genesis.mine(Some(50_000));

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let res = ConsensusValidator::validate_and_apply_block(
            &fake_genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        );

        assert!(res.is_err());
        let err_msg = res.unwrap_err();
        assert!(err_msg.contains("required premine amount and vesting schedule"));
    }

    #[test]
    fn test_rollback_intra_block_chained_transactions() {
        let kp_owner = KeyPair::generate();
        let kp_alice = KeyPair::generate();
        let kp_bob = KeyPair::generate();
        let kp_miner = KeyPair::generate();

        let owner_addr = pubkey_to_address(&kp_owner.public_key());
        let alice_addr = pubkey_to_address(&kp_alice.public_key());
        let bob_addr = pubkey_to_address(&kp_bob.public_key());
        let miner_addr = pubkey_to_address(&kp_miner.public_key());

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let mut genesis = Block::genesis(&owner_addr, &miner_addr, &miner_addr, &miner_addr);
        genesis.mine(Some(50_000));

        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();
        let gen_state_root = utxo_set.compute_state_root();

        // tx1: Owner spends tier 1 output to create UTXO for Alice
        let owner_outpoint = OutPoint::new(genesis.transactions[0].txid(), 3);
        let mut tx1 = Transaction::new(
            vec![TxInput::new(owner_outpoint, kp_owner.public_key())],
            vec![
                TxOutput::new(100_000 * COIN, alice_addr.clone()),
                TxOutput::new(100_000 * COIN - 20_000, owner_addr),
            ],
            genesis.header.timestamp + 15,
            20_000,
        );
        tx1.sign_input(0, &kp_owner).unwrap();
        let tx1_id = tx1.txid();

        // tx2: In the SAME block, Alice spends output 0 of tx1 to send coins to Bob!
        let alice_outpoint = OutPoint::new(tx1_id, 0);
        let mut tx2 = Transaction::new(
            vec![TxInput::new(alice_outpoint, kp_alice.public_key())],
            vec![
                TxOutput::new(60_000 * COIN, bob_addr),
                TxOutput::new(40_000 * COIN - 20_000, alice_addr),
            ],
            genesis.header.timestamp + 15,
            20_000,
        );
        tx2.sign_input(0, &kp_alice).unwrap();

        let cb1 = Transaction::new_coinbase(1, miner_addr, 40_000, genesis.header.timestamp + 15);
        let mut blk1 = Block::new(
            1,
            genesis.hash(),
            vec![cb1, tx1, tx2],
            genesis.header.difficulty_target,
            genesis.header.timestamp + 15,
        );
        blk1.header.utxo_root = blk1.compute_post_block_utxo_root(&utxo_set).unwrap();
        blk1.mine(Some(50_000));

        let b1_out = ConsensusValidator::validate_and_apply_block(
            &blk1,
            Some(&genesis.header),
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
        )
        .unwrap();

        // Rollback Block #1: Chained intra-block UTXO must be restored and removed cleanly without error
        let restored_supply = ConsensusValidator::rollback_block(
            &b1_out.undo_data,
            &mut utxo_set,
            &mut spent_images,
        )
        .unwrap();
        assert_eq!(restored_supply, gen_out.new_total_supply_atomic);
        assert_eq!(utxo_set.compute_state_root(), gen_state_root);
        assert!(spent_images.is_empty());
    }

    #[test]
    fn test_multi_block_reorg_sequential_rollback() {
        let kp_owner = KeyPair::generate();
        let kp_alice = KeyPair::generate();
        let kp_bob = KeyPair::generate();
        let kp_miner = KeyPair::generate();

        let owner_addr = pubkey_to_address(&kp_owner.public_key());
        let alice_addr = pubkey_to_address(&kp_alice.public_key());
        let bob_addr = pubkey_to_address(&kp_bob.public_key());
        let miner_addr = pubkey_to_address(&kp_miner.public_key());

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let mut genesis = Block::genesis(&owner_addr, &miner_addr, &miner_addr, &miner_addr);
        genesis.mine(Some(50_000));
        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();
        let gen_state_root = utxo_set.compute_state_root();

        // Block 1: owner -> alice
        let owner_op = OutPoint::new(genesis.transactions[0].txid(), 3);
        let mut tx1 = Transaction::new(
            vec![TxInput::new(owner_op, kp_owner.public_key())],
            vec![
                TxOutput::new(50_000 * COIN, alice_addr.clone()),
                TxOutput::new(150_000 * COIN - 20_000, owner_addr.clone()),
            ],
            genesis.header.timestamp + 10,
            20_000,
        );
        tx1.sign_input(0, &kp_owner).unwrap();

        let cb1 = Transaction::new_coinbase(1, miner_addr.clone(), 20_000, genesis.header.timestamp + 10);
        let mut blk1 = Block::new(
            1,
            genesis.hash(),
            vec![cb1, tx1.clone()],
            genesis.header.difficulty_target,
            genesis.header.timestamp + 10,
        );
        blk1.header.utxo_root = blk1.compute_post_block_utxo_root(&utxo_set).unwrap();
        blk1.mine(Some(50_000));

        let b1_out = ConsensusValidator::validate_and_apply_block(
            &blk1,
            Some(&genesis.header),
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
        )
        .unwrap();
        let b1_state_root = utxo_set.compute_state_root();

        // Block 2: alice -> bob
        let alice_op = OutPoint::new(tx1.txid(), 0);
        let mut tx2 = Transaction::new(
            vec![TxInput::new(alice_op, kp_alice.public_key())],
            vec![
                TxOutput::new(20_000 * COIN, bob_addr),
                TxOutput::new(30_000 * COIN - 20_000, alice_addr),
            ],
            blk1.header.timestamp + 10,
            20_000,
        );
        tx2.sign_input(0, &kp_alice).unwrap();

        let cb2 = Transaction::new_coinbase(2, miner_addr, 20_000, blk1.header.timestamp + 10);
        let blk2_diff = ProofOfWorkEngine::calculate_next_difficulty(&blk1.header, Some(&genesis.header));
        let mut blk2 = Block::new(2, blk1.hash(), vec![cb2, tx2], blk2_diff, blk1.header.timestamp + 10);
        blk2.header.utxo_root = blk2.compute_post_block_utxo_root(&utxo_set).unwrap();
        blk2.mine(Some(50_000));

        let b2_out = ConsensusValidator::validate_and_apply_block_with_context(
            &blk2,
            Some(&blk1.header),
            Some(&genesis.header),
            &[genesis.header.clone(), blk1.header.clone()],
            blk2.header.timestamp + 10,
            &mut utxo_set,
            &mut spent_images,
            b1_out.new_total_supply_atomic,
            None,
        )
        .unwrap();

        // Now sequential rollback for Reorg:
        // 1. Rollback Block 2
        let supply_after_rb2 = ConsensusValidator::rollback_block(
            &b2_out.undo_data,
            &mut utxo_set,
            &mut spent_images,
        )
        .expect("Rollback block 2 must succeed");
        assert_eq!(supply_after_rb2, b1_out.new_total_supply_atomic);
        assert_eq!(utxo_set.compute_state_root(), b1_state_root);

        // 2. Rollback Block 1
        let supply_after_rb1 = ConsensusValidator::rollback_block(
            &b1_out.undo_data,
            &mut utxo_set,
            &mut spent_images,
        )
        .expect("Rollback block 1 must succeed");
        assert_eq!(supply_after_rb1, gen_out.new_total_supply_atomic);
        assert_eq!(utxo_set.compute_state_root(), gen_state_root);
        assert!(spent_images.is_empty());
    }

    #[test]
    fn test_validator_enforces_difficulty_mtp11_future_drift_and_coinbase_height() {
        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());
        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let mut genesis = Block::genesis(&addr, &addr, &addr, &addr);
        genesis.mine(Some(50_000));
        let gen_out = ConsensusValidator::validate_and_apply_block_with_context(
            &genesis,
            None,
            None,
            &[],
            genesis.header.timestamp + 15,
            &mut utxo_set,
            &mut spent_images,
            0,
            None,
        )
        .unwrap();

        let now = genesis.header.timestamp + 30;
        let expected_diff =
            ProofOfWorkEngine::calculate_next_difficulty(&genesis.header, Some(&genesis.header));

        // 1. Wrong difficulty target must fail
        let mut bad_diff = Block::new(
            1,
            genesis.hash(),
            vec![Transaction::new_coinbase(1, addr.clone(), 0, genesis.header.timestamp + 15)],
            expected_diff + 1,
            genesis.header.timestamp + 15,
        );
        bad_diff.mine(Some(100_000));
        let err_diff = ConsensusValidator::validate_and_apply_block_with_context(
            &bad_diff,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            now,
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
            None,
        )
        .unwrap_err();
        assert!(err_diff.contains("difficulty target"), "{}", err_diff);

        // 2. Timestamp <= MTP-11 must fail
        let mut bad_mtp = Block::new(
            1,
            genesis.hash(),
            vec![Transaction::new_coinbase(1, addr.clone(), 0, genesis.header.timestamp)],
            expected_diff,
            genesis.header.timestamp,
        );
        bad_mtp.mine(Some(100_000));
        let err_mtp = ConsensusValidator::validate_and_apply_block_with_context(
            &bad_mtp,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            now,
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
            None,
        )
        .unwrap_err();
        assert!(err_mtp.contains("MTP-11"), "{}", err_mtp);

        // 3. Future drift beyond 120s must fail
        let mut bad_future = Block::new(
            1,
            genesis.hash(),
            vec![Transaction::new_coinbase(1, addr.clone(), 0, now + 121)],
            expected_diff,
            now + 121,
        );
        bad_future.mine(Some(100_000));
        let err_future = ConsensusValidator::validate_and_apply_block_with_context(
            &bad_future,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            now,
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
            None,
        )
        .unwrap_err();
        assert!(err_future.contains("future drift"), "{}", err_future);

        // 4. Coinbase missing or wrong block_height commitment must fail
        let mut bad_cb = Transaction::new_coinbase(1, addr, 0, genesis.header.timestamp + 15);
        bad_cb.block_height = Some(99);
        let mut bad_cb_blk = Block::new(
            1,
            genesis.hash(),
            vec![bad_cb],
            expected_diff,
            genesis.header.timestamp + 15,
        );
        bad_cb_blk.mine(Some(100_000));
        let err_cb = ConsensusValidator::validate_and_apply_block_with_context(
            &bad_cb_blk,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            now,
            &mut utxo_set,
            &mut spent_images,
            gen_out.new_total_supply_atomic,
            None,
        )
        .unwrap_err();
        assert!(err_cb.contains("block_height"), "{}", err_cb);
    }

    #[test]
    fn test_v3_hybrid_tx_and_session_key_spend_cap_expiry_consensus() {
        use crate::config::{CHAIN_ID, MIN_RELAY_TX_FEE};
        use crate::crypto::pq_shield::{
            HybridKeyPair, MlDsa44KeyPair, SessionKeyGrant, SessionSpendTracker, BLOCKS_PER_DAY,
        };
        use crate::primitives::transaction::{HybridProofV3, HybridTransactionV3};

        let alice_hybrid = HybridKeyPair::generate().unwrap();
        let alice_addr = pubkey_to_address(&alice_hybrid.ed25519.public_key());
        let bob = KeyPair::generate();
        let bob_addr = pubkey_to_address(&bob.public_key());
        let miner = KeyPair::generate();
        let miner_addr = pubkey_to_address(&miner.public_key());

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();
        let mut genesis = Block::genesis(&alice_addr, &miner_addr, &miner_addr, &miner_addr);
        genesis.mine(Some(50_000));
        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();

        let owner_op = OutPoint::new(genesis.transactions[0].txid(), 3);
        let owner_val = utxo_set.get_utxo(&owner_op).unwrap().amount;
        let fee = MIN_RELAY_TX_FEE;

        // 1. Valid HybridTransactionV3 (Ed25519 + ML-DSA-44)
        let mut v3_tx = HybridTransactionV3::sign_hybrid(
            &alice_hybrid,
            CHAIN_ID,
            vec![owner_op.clone()],
            vec![
                TxOutput::new(50_000 * COIN, bob_addr.clone()),
                TxOutput::new(owner_val - 50_000 * COIN - fee, alice_addr.clone()),
            ],
            genesis.header.timestamp + 15,
            fee,
        )
        .unwrap();
        assert!(v3_tx.verify_signatures_for_chain(CHAIN_ID).is_ok());

        // Tampering ML-DSA-44 fails consensus validation
        let mut bad_pq = v3_tx.clone();
        if let HybridProofV3::PqHybrid {
            ref mut mldsa44_signature,
            ..
        } = bad_pq.inputs[0].proof
        {
            mldsa44_signature[0] ^= 0xFF;
        }
        let mut sessions = SessionSpendTracker::default();
        assert!(ConsensusValidator::apply_v3_hybrid_transaction(
            &bad_pq,
            1,
            &mut utxo_set,
            &mut spent_images,
            &mut sessions,
            gen_out.new_total_supply_atomic,
            None,
        )
        .is_err());

        // Apply valid v3 tx
        let v3_txid = ConsensusValidator::apply_v3_hybrid_transaction(
            &mut v3_tx,
            1,
            &mut utxo_set,
            &mut spent_images,
            &mut sessions,
            gen_out.new_total_supply_atomic,
            None,
        )
        .unwrap();
        assert!(utxo_set.verify_supply_invariant().unwrap() <= MAX_SUPPLY);

        // 2. Session key grant spend cap + expiry enforcement in consensus
        let change_op = OutPoint::new(v3_txid, 1);
        let change_val = utxo_set.get_utxo(&change_op).unwrap().amount;
        let agent = KeyPair::generate();
        let agent_pq = MlDsa44KeyPair::generate().unwrap();
        let grant = SessionKeyGrant::sign_grant(
            &alice_hybrid.ed25519,
            agent.public_key(),
            10_000 * COIN,
            20_000 * COIN,
            BLOCKS_PER_DAY + 100,
            CHAIN_ID,
        )
        .unwrap();

        // Exceeds daily cap (12,000 EQX > 10,000 EQX/day) -> rejected
        let over_cap_tx = HybridTransactionV3::sign_session(
            grant.clone(),
            &agent,
            &agent_pq,
            CHAIN_ID,
            vec![change_op.clone()],
            vec![
                TxOutput::new(12_000 * COIN, bob_addr.clone()),
                TxOutput::new(change_val - 12_000 * COIN - fee, alice_addr.clone()),
            ],
            genesis.header.timestamp + 30,
            fee,
        )
        .unwrap();
        assert!(ConsensusValidator::apply_v3_hybrid_transaction(
            &over_cap_tx,
            2,
            &mut utxo_set,
            &mut spent_images,
            &mut sessions,
            gen_out.new_total_supply_atomic,
            None,
        )
        .is_err());

        // Expired height (>= expires_at_height) -> rejected
        let ok_tx = HybridTransactionV3::sign_session(
            grant.clone(),
            &agent,
            &agent_pq,
            CHAIN_ID,
            vec![change_op],
            vec![
                TxOutput::new(5_000 * COIN, bob_addr),
                TxOutput::new(change_val - 5_000 * COIN - fee, alice_addr),
            ],
            genesis.header.timestamp + 45,
            fee,
        )
        .unwrap();
        assert!(ConsensusValidator::apply_v3_hybrid_transaction(
            &ok_tx,
            BLOCKS_PER_DAY + 100,
            &mut utxo_set,
            &mut spent_images,
            &mut sessions,
            gen_out.new_total_supply_atomic,
            None,
        )
        .is_err());

        // Valid height (< expires_at_height) and within daily cap succeeds
        let ok_res = ConsensusValidator::apply_v3_hybrid_transaction(
            &ok_tx,
            2,
            &mut utxo_set,
            &mut spent_images,
            &mut sessions,
            gen_out.new_total_supply_atomic,
            None,
        );
        assert!(ok_res.is_ok());

        // Regression 1: Spend on Day 1 followed by non-monotonic eval_height on Day 0 must fail
        sessions
            .record_spend(&grant, 100, BLOCKS_PER_DAY, CHAIN_ID)
            .expect("Day 1 spend");
        assert!(sessions
            .record_spend(&grant, 0, 0, CHAIN_ID)
            .is_err());

        // Regression 2: Swapping ML-DSA-44 key in SessionSpend without agent re-signing must fail
        let mut tampered_tx = ok_tx.clone();
        let rogue_pq = MlDsa44KeyPair::generate().unwrap();
        let rogue_sig = rogue_pq
            .sign_domain(
                b"EQX_MAINNET_TX_SIGNING_V3",
                &HybridTransactionV3::session_spend_binding_payload(
                    &tampered_tx.signing_message(),
                    rogue_pq.public_key_bytes(),
                ),
            )
            .unwrap();
        if let crate::primitives::transaction::HybridProofV3::SessionSpend {
            ref mut mldsa44_pubkey,
            ref mut mldsa44_signature,
            ..
        } = tampered_tx.inputs[0].proof
        {
            *mldsa44_pubkey = rogue_pq.public_key_bytes().to_vec();
            *mldsa44_signature = rogue_sig;
        }
        assert!(tampered_tx.verify_signatures_for_chain(CHAIN_ID).is_err());
    }

    #[test]
    fn test_redteam_p2_consensus_headers_timelock_u64max_supply_and_reorg_guard() {
        use crate::consensus::fork_choice::ForkResolver;
        use crate::crypto::keys::KeyPair;
        use crate::primitives::block::Block;
        use crate::primitives::transaction::{Transaction, TxInput, TxOutput};
        use crate::wallet::address::pubkey_to_address;

        let addr = pubkey_to_address(&KeyPair::generate().public_key());
        let mut genesis = Block::genesis(&addr, &addr, &addr, &addr);
        genesis.mine(Some(100_000));
        let gen_hash = genesis.hash();

        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();
        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();

        // 1. Coinbase over-minting (+1 atomic above allowed subsidy) rejected
        let allowed_sub = calculate_capped_block_reward(1, gen_out.new_total_supply_atomic);
        let inflated_cb = Transaction::new_coinbase(1, addr.clone(), allowed_sub + 1, 1_729_468_815);
        let mut bad_cb_blk = Block::new(1, gen_hash, vec![inflated_cb], genesis.header.difficulty_target, 1_729_468_815);
        bad_cb_blk.mine(Some(50_000));
        assert!(ConsensusValidator::validate_and_apply_block_with_context(
            &bad_cb_blk,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            1_729_468_820,
            &mut utxo_set.clone(),
            &mut spent_images.clone(),
            gen_out.new_total_supply_atomic,
            None,
        )
        .is_err());

        // 2. Future timestamp manipulation (> now + 120s) and MTP time-warp (<= MTP) rejected
        let valid_cb = Transaction::new_coinbase(1, addr.clone(), allowed_sub, 1_729_468_950);
        let mut future_blk = Block::new(1, gen_hash, vec![valid_cb], genesis.header.difficulty_target, 1_729_468_950);
        future_blk.mine(Some(50_000));
        assert!(ConsensusValidator::validate_and_apply_block_with_context(
            &future_blk,
            Some(&genesis.header),
            Some(&genesis.header),
            &[genesis.header.clone()],
            1_729_468_800, // now + 120 = 1_729_468_920 < 1_729_468_950
            &mut utxo_set.clone(),
            &mut spent_images.clone(),
            gen_out.new_total_supply_atomic,
            None,
        )
        .is_err());

        // 3. ForkResolver rejects MTP-11 time-warp headers before body staging
        let mut resolver = ForkResolver::new(genesis.header.clone());
        let mut timewarp_hdr = Block::new(
            1,
            gen_hash,
            vec![Transaction::new_coinbase(1, addr.clone(), 0, genesis.header.timestamp)],
            genesis.header.difficulty_target,
            genesis.header.timestamp, // equal to MTP-11 -> must reject!
        );
        timewarp_hdr.mine(Some(50_000));
        assert!(resolver.stage_candidate_header(timewarp_hdr.header).is_err());

        // 4. Timelock edge cases: unlock_height - 1 (locked), unlock_height (unlocked), u64::MAX (locked)
        let alice = KeyPair::generate();
        let alice_addr = pubkey_to_address(&alice.public_key());
        let op_exact = OutPoint::new([0xAA; 32], 0);
        let op_max = OutPoint::new([0xBB; 32], 0);
        utxo_set
            .add_utxo_checked(op_exact.clone(), TxOutput::new_timelocked(1_000_000, alice_addr.clone(), 5))
            .unwrap();
        utxo_set
            .add_utxo_checked(op_max.clone(), TxOutput::new_timelocked(1_000_000, alice_addr, u64::MAX))
            .unwrap();
        assert!(utxo_set.verify_utxo_spendable(&op_exact, &alice.public_key(), 4).is_err());
        assert!(utxo_set.verify_utxo_spendable(&op_exact, &alice.public_key(), 5).is_ok());
        assert!(utxo_set
            .verify_utxo_spendable(&op_max, &alice.public_key(), u64::MAX - 1)
            .is_err());
        let _ = TxInput::new(op_exact, alice.public_key());
    }

    #[test]
    fn test_century_safe_validator_utxo_root_and_script_version_isolation() {
        use crate::crypto::pq_shield::HybridKeyPair;

        let alice = HybridKeyPair::generate().unwrap();
        let alice_addr = pubkey_to_address(&alice.ed25519.public_key());
        let mut utxo_set = UtxoSet::new();
        let mut spent_images = HashSet::new();

        let mut genesis = Block::genesis(&alice_addr, &alice_addr, &alice_addr, &alice_addr);
        genesis.mine(Some(50_000));

        // 1. Tampering genesis.header.utxo_root must be rejected
        let mut bad_gen = genesis.clone();
        bad_gen.header.utxo_root[0] ^= 0xFF;
        bad_gen.mine(Some(50_000));
        assert!(ConsensusValidator::validate_and_apply_block(
            &bad_gen,
            None,
            &mut utxo_set.clone(),
            &mut spent_images.clone(),
            0
        )
        .is_err());

        let gen_out = ConsensusValidator::validate_and_apply_block(
            &genesis,
            None,
            &mut utxo_set,
            &mut spent_images,
            0,
        )
        .unwrap();

        // 2. V1 Transaction CANNOT spend a V2HybridPq UTXO
        let v2_op = OutPoint::new([0xDDu8; 32], 0);
        let mut utxo_with_v2 = utxo_set.clone();
        utxo_with_v2
            .add_utxo_checked(v2_op.clone(), TxOutput::new_hybrid_pq(10 * COIN, alice_addr.clone()))
            .unwrap();
        let mut v1_spend_v2 = Transaction::new(
            vec![TxInput::new(v2_op.clone(), alice.ed25519.public_key())],
            vec![TxOutput::new(10 * COIN - 10_000, alice_addr.clone())],
            genesis.header.timestamp + 15,
            10_000,
        );
        v1_spend_v2.sign_input(0, &alice.ed25519).unwrap();

        let cb1 = Transaction::new_coinbase(1, alice_addr.clone(), 10_000, genesis.header.timestamp + 15);
        let mut blk1 = Block::new(
            1,
            genesis.hash(),
            vec![cb1, v1_spend_v2],
            genesis.header.difficulty_target,
            genesis.header.timestamp + 15,
        );
        blk1.mine(Some(50_000));
        assert!(ConsensusValidator::validate_and_apply_block(
            &blk1,
            Some(&genesis.header),
            &mut utxo_with_v2,
            &mut spent_images,
            gen_out.new_total_supply_atomic + 10 * COIN,
        )
        .is_err());

        // 3. Reject unsupported ScriptVersion (0, 3, 255) & V2->V1 cross-version signature replay
        for bad_sv in [0u8, 3u8, 255u8] {
            let mut bad_out = TxOutput::new(10 * COIN - 10_000, alice_addr.clone());
            bad_out.script_version = bad_sv;
            let mut bad_tx = Transaction::new(
                vec![TxInput::new(OutPoint::new([0xAAu8; 32], 0), alice.ed25519.public_key())],
                vec![bad_out],
                genesis.header.timestamp + 15,
                10_000,
            );
            bad_tx.sign_input(0, &alice.ed25519).unwrap();
            assert!(bad_tx.total_output_amount().is_err());
        }
        assert!(utxo_with_v2
            .verify_utxo_spendable_for_script(
                &v2_op,
                &alice.ed25519.public_key(),
                1,
                ScriptVersion::V1Ed25519
            )
            .is_err());
        let v1_op = OutPoint::new([0xCCu8; 32], 0);
        utxo_with_v2
            .add_utxo_checked(v1_op.clone(), TxOutput::new(10 * COIN, alice_addr))
            .unwrap();
        assert!(utxo_with_v2
            .verify_utxo_spendable_for_script(
                &v1_op,
                &alice.ed25519.public_key(),
                1,
                ScriptVersion::V2HybridPq
            )
            .is_err());
    }
}