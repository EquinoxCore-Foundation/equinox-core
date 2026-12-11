import { generateMnemonic, mnemonicToSeedSync, validateMnemonic, wordlists } from "bip39";
import { HDNodeWallet, SigningKey, encodeBase58, getBytes, keccak256 } from "ethers";
import { ed25519 } from "@noble/curves/ed25519";
import { hmac } from "@noble/hashes/hmac";
import { ripemd160 } from "@noble/hashes/ripemd160";
import { sha256 } from "@noble/hashes/sha256";
import { sha512 } from "@noble/hashes/sha512";

const EVM_PATH = "m/44'/60'/0'/0/0";
const BTC_BIP84_PREFIX = "m/84'/0'/0'/0";
const TRON_BIP44_PREFIX = "m/44'/195'/0'/0";
const EQX_ADDRESS_VERSION = 0x21;
const TRON_ADDRESS_VERSION = 0x41;
const HARDENED_OFFSET = 0x80000000;
const BECH32_CHARSET = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32_GENERATOR = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
const KDF_ITERATIONS = 210000;
const ENGLISH_WORDLIST = wordlists.english;
const VAULT_AAD = new TextEncoder().encode("equinox-desktop-vault-v1");

function secureRandomBytes(length) {
  if (!globalThis.crypto || !globalThis.crypto.getRandomValues) {
    throw new Error("A cryptographically secure random number generator is required.");
  }
  return globalThis.crypto.getRandomValues(new Uint8Array(length));
}

function normalizeMnemonic(phrase) {
  return String(phrase || "").trim().toLowerCase().split(/\s+/).join(" ");
}

function generateWalletMnemonic() {
  return generateMnemonic(128, undefined, ENGLISH_WORDLIST);
}

function validateWalletMnemonic(phrase) {
  const normalized = normalizeMnemonic(phrase);
  return normalized.split(" ").length === 12 && validateMnemonic(normalized, ENGLISH_WORDLIST);
}

function deriveEvmAddress(phrase) {
  const normalized = normalizeMnemonic(phrase);
  if (!validateWalletMnemonic(normalized)) {
    throw new Error("Invalid 12-word BIP-39 recovery phrase");
  }
  return HDNodeWallet.fromPhrase(normalized, "", EVM_PATH).address;
}

function base58CheckEncode(versionByte, payload20Bytes) {
  if (!(payload20Bytes instanceof Uint8Array) || payload20Bytes.length !== 20) {
    throw new Error("Base58Check payload must be 20 bytes.");
  }
  const versioned = new Uint8Array(21);
  versioned[0] = versionByte & 0xff;
  versioned.set(payload20Bytes, 1);
  const checksum = sha256(sha256(versioned));
  const full = new Uint8Array(25);
  full.set(versioned, 0);
  full.set(checksum.slice(0, 4), 21);
  return encodeBase58(full);
}

function bech32Polymod(values) {
  let chk = 1;
  for (let p = 0; p < values.length; ++p) {
    const top = chk >> 25;
    chk = ((chk & 0x1ffffff) << 5) ^ values[p];
    for (let i = 0; i < 5; ++i) {
      if ((top >> i) & 1) chk ^= BECH32_GENERATOR[i];
    }
  }
  return chk;
}

function bech32HrpExpand(hrp) {
  const ret = [];
  for (let p = 0; p < hrp.length; ++p) ret.push(hrp.charCodeAt(p) >> 5);
  ret.push(0);
  for (let q = 0; q < hrp.length; ++q) ret.push(hrp.charCodeAt(q) & 31);
  return ret;
}

function convertBits8To5(data, pad) {
  let acc = 0;
  let bits = 0;
  const ret = [];
  const maxv = 31;
  for (let p = 0; p < data.length; ++p) {
    acc = (acc << 8) | (data[p] & 0xff);
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      ret.push((acc >> bits) & maxv);
    }
  }
  if (pad && bits > 0) ret.push((acc << (5 - bits)) & maxv);
  return ret;
}

function encodeSegwitBech32(hrp, version, program20Bytes) {
  const words = [version, ...convertBits8To5(program20Bytes, true)];
  const values = [...bech32HrpExpand(hrp), ...words, 0, 0, 0, 0, 0, 0];
  const mod = bech32Polymod(values) ^ 1;
  const combined = [...words];
  for (let p = 0; p < 6; ++p) {
    combined.push((mod >> (5 * (5 - p))) & 31);
  }
  let out = `${hrp}1`;
  for (const w of combined) out += BECH32_CHARSET.charAt(w);
  return out;
}

function deriveSlip10Ed25519(seed64, hardenedIndices) {
  const masterDigest = hmac(sha512, new TextEncoder().encode("ed25519 seed"), seed64);
  let key = masterDigest.slice(0, 32);
  let chainCode = masterDigest.slice(32, 64);

  for (const index of hardenedIndices) {
    const data = new Uint8Array(37);
    data[0] = 0x00;
    data.set(key, 1);
    const hardened = (index | HARDENED_OFFSET) >>> 0;
    data[33] = (hardened >>> 24) & 0xff;
    data[34] = (hardened >>> 16) & 0xff;
    data[35] = (hardened >>> 8) & 0xff;
    data[36] = hardened & 0xff;
    const child = hmac(sha512, chainCode, data);
    key = child.slice(0, 32);
    chainCode = child.slice(32, 64);
  }

  return {
    privateKey: key,
    publicKey: ed25519.getPublicKey(key),
  };
}

function deriveMultiChainAddresses(phrase, accountIndex = 0) {
  const normalized = normalizeMnemonic(phrase);
  if (!validateWalletMnemonic(normalized)) {
    throw new Error("Invalid 12-word BIP-39 recovery phrase");
  }
  const idx = Number.isInteger(accountIndex) && accountIndex >= 0 ? accountIndex : 0;
  const seed = mnemonicToSeedSync(normalized);
  const master = HDNodeWallet.fromSeed(seed);

  // 1. Bitcoin Native SegWit (BIP-84: m/84'/0'/0'/0/i)
  const btcNode = master.derivePath(`${BTC_BIP84_PREFIX}/${idx}`);
  const btcPubCompressed = getBytes(btcNode.publicKey);
  const btcHash160 = ripemd160(sha256(btcPubCompressed));
  const btcSegwit = encodeSegwitBech32("bc", 0, btcHash160);

  // 2. EVM Shared (BIP-44: m/44'/60'/0'/0/i)
  const evmNode = master.derivePath(`m/44'/60'/0'/0/${idx}`);
  const evmAddress = evmNode.address;

  // 3. TRON TRC-20 (BIP-44: m/44'/195'/0'/0/i)
  const tronNode = master.derivePath(`${TRON_BIP44_PREFIX}/${idx}`);
  const tronPubUncompressed = getBytes(SigningKey.computePublicKey(tronNode.privateKey, false));
  const tronKeccak = getBytes(keccak256(tronPubUncompressed.slice(1)));
  const tronAddress = base58CheckEncode(TRON_ADDRESS_VERSION, tronKeccak.slice(12, 32));

  // 4. Solana SPL (SLIP-0010 Ed25519: m/44'/501'/i'/0')
  const solPair = deriveSlip10Ed25519(seed, [44, 501, idx, 0]);
  const solAddress = encodeBase58(solPair.publicKey);

  // 5. Equinox Native L1 (SLIP-0010 Ed25519: m/44'/9333'/i'/0')
  const eqxPair = deriveSlip10Ed25519(seed, [44, 9333, idx, 0]);
  const eqxHash160 = ripemd160(sha256(eqxPair.publicKey));
  const eqxAddress = base58CheckEncode(EQX_ADDRESS_VERSION, eqxHash160);

  return Object.freeze({
    accountIndex: idx,
    EQX_NATIVE: eqxAddress,
    EVM_SHARED: evmAddress,
    BTC_SEGWIT: btcSegwit,
    SOLANA_SPL: solAddress,
    TRON_TRC20: tronAddress,
    eqx_native: eqxAddress,
    eth_erc20: evmAddress,
    bnb_bep20: evmAddress,
    btc_native_segwit: btcSegwit,
    sol_mainnet: solAddress,
    tron_trc20: tronAddress,
  });
}

function toBase64(bytes) {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function fromBase64(value) {
  const binary = atob(value);
  return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}

async function deriveVaultKey(password, salt, usages) {
  if (typeof password !== "string" || password.length < 8) {
    throw new Error("Password must be at least 8 characters.");
  }
  const material = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(password),
    "PBKDF2",
    false,
    ["deriveKey"],
  );
  return crypto.subtle.deriveKey(
    {
      name: "PBKDF2",
      salt,
      iterations: KDF_ITERATIONS,
      hash: "SHA-256",
    },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    usages,
  );
}

async function encryptMnemonic(phrase, password) {
  const normalized = normalizeMnemonic(phrase);
  if (!validateWalletMnemonic(normalized)) {
    throw new Error("Invalid 12-word BIP-39 recovery phrase");
  }
  const salt = secureRandomBytes(16);
  const nonce = secureRandomBytes(12);
  const key = await deriveVaultKey(password, salt, ["encrypt"]);
  const ciphertext = await crypto.subtle.encrypt(
    { name: "AES-GCM", iv: nonce, additionalData: VAULT_AAD, tagLength: 128 },
    key,
    new TextEncoder().encode(normalized),
  );
  return {
    version: 1,
    kdf: "PBKDF2-HMAC-SHA256",
    iterations: KDF_ITERATIONS,
    salt: toBase64(salt),
    nonce: toBase64(nonce),
    ciphertext: toBase64(new Uint8Array(ciphertext)),
  };
}

async function decryptMnemonic(vault, password) {
  if (
    !vault ||
    vault.version !== 1 ||
    vault.kdf !== "PBKDF2-HMAC-SHA256" ||
    vault.iterations !== KDF_ITERATIONS
  ) {
    throw new Error("Encrypted wallet vault is invalid.");
  }
  try {
    const key = await deriveVaultKey(password, fromBase64(vault.salt), ["decrypt"]);
    const plaintext = await crypto.subtle.decrypt(
      {
        name: "AES-GCM",
        iv: fromBase64(vault.nonce),
        additionalData: VAULT_AAD,
        tagLength: 128,
      },
      key,
      fromBase64(vault.ciphertext),
    );
    const phrase = normalizeMnemonic(
      new TextDecoder("utf-8", { fatal: true }).decode(plaintext),
    );
    if (!validateWalletMnemonic(phrase)) {
      throw new Error("Encrypted wallet vault is invalid.");
    }
    return phrase;
  } catch (error) {
    if (error instanceof Error && error.message === "Encrypted wallet vault is invalid.") {
      throw error;
    }
    throw new Error("Incorrect password");
  }
}

globalThis.EQX_WALLET_CRYPTO = Object.freeze({
  evmPath: EVM_PATH,
  generateMnemonic: generateWalletMnemonic,
  normalizeMnemonic,
  validateMnemonic: validateWalletMnemonic,
  deriveEvmAddress,
  deriveMultiChainAddresses,
  encryptMnemonic,
  decryptMnemonic,
});
