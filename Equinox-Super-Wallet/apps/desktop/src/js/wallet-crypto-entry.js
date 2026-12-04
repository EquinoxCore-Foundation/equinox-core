import { generateMnemonic, validateMnemonic, wordlists } from "bip39";
import { HDNodeWallet } from "ethers";

const EVM_PATH = "m/44'/60'/0'/0/0";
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
  encryptMnemonic,
  decryptMnemonic,
});
