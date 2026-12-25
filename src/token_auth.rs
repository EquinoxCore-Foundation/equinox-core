use crate::config::Network;
use crate::crypto::keys::{verify_signature, PublicKeyBytes, SignatureBytes};

const DOMAIN_SEP: &[u8] = b"EQUINOX_TOKEN_TX_V1:";

fn push_lp(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

/// Builds a domain-, network-, and length-prefixed signing message for native token deployment.
pub fn build_deploy_message_with_network(
    network: Network,
    chain_id: u64,
    creator: &str,
    name: &str,
    ticker: &str,
    decimals: u8,
    total_supply: u128,
    nonce: u64,
    expiry_unix: u64,
) -> Vec<u8> {
    let mut msg = Vec::with_capacity(128);
    msg.extend_from_slice(b"EQUINOX_TOKEN_TX_V2:");
    push_lp(&mut msg, network.as_str());
    msg.extend_from_slice(&chain_id.to_le_bytes());
    msg.extend_from_slice(b"DEPLOY:");
    push_lp(&mut msg, creator.trim());
    push_lp(&mut msg, name.trim());
    push_lp(&mut msg, &ticker.trim().to_ascii_uppercase());
    msg.push(decimals);
    msg.extend_from_slice(&total_supply.to_le_bytes());
    msg.extend_from_slice(&nonce.to_le_bytes());
    msg.extend_from_slice(&expiry_unix.to_le_bytes());
    msg
}

/// Builds a domain-, network-, and length-prefixed signing message for native token transfers.
pub fn build_transfer_message_with_network(
    network: Network,
    chain_id: u64,
    asset_id: &str,
    from: &str,
    to: &str,
    amount: u128,
    nonce: u64,
    expiry_unix: u64,
) -> Vec<u8> {
    let mut msg = Vec::with_capacity(160);
    msg.extend_from_slice(b"EQUINOX_TOKEN_TX_V2:");
    push_lp(&mut msg, network.as_str());
    msg.extend_from_slice(&chain_id.to_le_bytes());
    msg.extend_from_slice(b"TRANSFER:");
    push_lp(&mut msg, asset_id.trim());
    push_lp(&mut msg, from.trim());
    push_lp(&mut msg, to.trim());
    msg.extend_from_slice(&amount.to_le_bytes());
    msg.extend_from_slice(&nonce.to_le_bytes());
    msg.extend_from_slice(&expiry_unix.to_le_bytes());
    msg
}

/// Builds a deterministic signing message for native token deployment.
pub fn build_deploy_message_with_expiry(
    creator: &str,
    name: &str,
    ticker: &str,
    decimals: u8,
    total_supply: u128,
    nonce: u64,
    expiry_unix: u64,
) -> Vec<u8> {
    let mut msg = Vec::new();
    msg.extend_from_slice(DOMAIN_SEP);
    msg.extend_from_slice(b"DEPLOY:");
    msg.extend_from_slice(creator.trim().as_bytes());
    msg.push(b':');
    msg.extend_from_slice(name.trim().as_bytes());
    msg.push(b':');
    msg.extend_from_slice(ticker.trim().to_ascii_uppercase().as_bytes());
    msg.push(b':');
    msg.push(decimals);
    msg.extend_from_slice(&total_supply.to_le_bytes());
    msg.extend_from_slice(&nonce.to_le_bytes());
    msg.extend_from_slice(&expiry_unix.to_le_bytes());
    msg
}

/// Builds a deterministic signing message for native token operations.
pub fn build_transfer_message(asset_id: &str, from: &str, to: &str, amount: u128, nonce: u64) -> Vec<u8> {
    let mut msg = Vec::new();
    msg.extend_from_slice(DOMAIN_SEP);
    msg.extend_from_slice(b"TRANSFER:");
    msg.extend_from_slice(asset_id.as_bytes());
    msg.push(b':');
    msg.extend_from_slice(from.as_bytes());
    msg.push(b':');
    msg.extend_from_slice(to.as_bytes());
    msg.push(b':');
    msg.extend_from_slice(&amount.to_le_bytes());
    msg.extend_from_slice(&nonce.to_le_bytes());
    msg
}

/// Builds a deterministic signing message with explicit expiry for native token RPC transfers.
pub fn build_transfer_message_with_expiry(
    asset_id: &str,
    from: &str,
    to: &str,
    amount: u128,
    nonce: u64,
    expiry_unix: u64,
) -> Vec<u8> {
    let mut msg = build_transfer_message(asset_id, from.trim(), to.trim(), amount, nonce);
    msg.extend_from_slice(&expiry_unix.to_le_bytes());
    msg
}

/// Verifies an Ed25519 signature against a 32-byte public key and message using canonical `crypto::keys::verify_signature`.
pub fn verify_ed25519_signature(
    pubkey_bytes: &[u8],
    message: &[u8],
    sig_bytes: &[u8],
) -> Result<(), String> {
    let pk_arr: PublicKeyBytes = pubkey_bytes
        .try_into()
        .map_err(|_| "Public key must be exactly 32 bytes".to_string())?;
    let sig_arr: SignatureBytes = sig_bytes
        .try_into()
        .map_err(|_| "Signature must be exactly 64 bytes".to_string())?;

    if verify_signature(&pk_arr, message, &sig_arr) {
        Ok(())
    } else {
        Err("Invalid Ed25519 signature".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn test_ed25519_token_signature_verification() {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let pubkey = signing_key.verifying_key().to_bytes();

        let msg = build_transfer_message("eqx_asset_abc", "eqx1alice", "eqx1bob", 500, 1);
        let sig = signing_key.sign(&msg).to_bytes();

        // Valid signature must pass
        assert!(verify_ed25519_signature(&pubkey, &msg, &sig).is_ok());

        // Tampered amount must fail
        let tampered = build_transfer_message("eqx_asset_abc", "eqx1alice", "eqx1bob", 999, 1);
        assert!(verify_ed25519_signature(&pubkey, &tampered, &sig).is_err());
    }
}