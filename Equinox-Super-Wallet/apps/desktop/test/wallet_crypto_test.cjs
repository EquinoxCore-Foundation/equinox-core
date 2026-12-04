const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

require("../src/js/wallet-crypto.bundle.js");

const walletCrypto = globalThis.EQX_WALLET_CRYPTO;
const vectorMnemonic =
  "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

test("generates valid 12-word English BIP-39 phrases", () => {
  const phrase = walletCrypto.generateMnemonic();
  assert.equal(phrase.split(" ").length, 12);
  assert.equal(walletCrypto.validateMnemonic(phrase), true);
});

test("rejects fake words and invalid checksum phrases", () => {
  for (const word of ["aurora", "zephyr", "solstice"]) {
    const phrase = `${word} abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about`;
    assert.equal(walletCrypto.validateMnemonic(phrase), false);
  }
  assert.equal(
    walletCrypto.validateMnemonic(
      "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon",
    ),
    false,
  );
});

test("matches the MetaMask BIP-44 first-account address", () => {
  assert.equal(
    walletCrypto.deriveEvmAddress(vectorMnemonic),
    "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
  );
});

test("AES-GCM vault unlock rejects a wrong password", async () => {
  await assert.rejects(
    walletCrypto.encryptMnemonic(vectorMnemonic, "short"),
    /8 characters/,
  );
  const encrypted = await walletCrypto.encryptMnemonic(
    vectorMnemonic,
    "correct-horse-battery",
  );
  assert.equal(JSON.stringify(encrypted).includes(vectorMnemonic), false);
  await assert.rejects(
    walletCrypto.decryptMnemonic(encrypted, "incorrect-horse-battery"),
    /Incorrect password/,
  );
  assert.equal(
    await walletCrypto.decryptMnemonic(encrypted, "correct-horse-battery"),
    vectorMnemonic,
  );
});

test("desktop wallet import and unlock enforce BIP-39 and the exact password", async () => {
  const values = new Map();
  const context = {
    EQX_WALLET_CRYPTO: walletCrypto,
    localStorage: {
      getItem: (key) => values.get(key) || null,
      setItem: (key, value) => values.set(key, value),
    },
    window: { crypto: globalThis.crypto },
  };
  vm.runInNewContext(
    fs.readFileSync(path.join(__dirname, "../src/js/auth.js"), "utf8"),
    context,
  );
  const auth = context.EQX_AUTH;
  const invalid = await auth.recoverAccount(
    "horizon vertex zephyr solstice abandon ability able about above absent absorb abstract",
    "correct-password",
  );
  assert.equal(invalid.ok, false);
  assert.equal(invalid.msg, "Invalid 12-word BIP-39 recovery phrase");

  const generated = auth.generateFreshSeedAndChallenge();
  const password = "wallet-password-123";
  const registered = await auth.registerAccount(
    "Desktop test wallet",
    password,
    generated.expectedWord,
  );
  assert.equal(registered.ok, true);
  const stored = values.get(auth.storageKey);
  assert.equal(stored.includes(generated.seed), false);

  assert.equal((await auth.verifyLogin(registered.wallet.address, password)).ok, true);
  const rejected = await auth.verifyLogin(registered.wallet.address, "wrong-password-123");
  assert.equal(rejected.ok, false);
  assert.equal(rejected.msg, "Incorrect password");
});
