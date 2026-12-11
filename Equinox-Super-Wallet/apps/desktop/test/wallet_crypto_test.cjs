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

test("multi-chain deposit addresses match real BIP-32/44/84 & SLIP-0010 keys and disable when locked", async () => {
  const { HDNodeWallet } = require("ethers");
  const { mnemonicToSeedSync } = require("bip39");
  const { ed25519 } = require("@noble/curves/ed25519");
  const { hmac } = require("@noble/hashes/hmac");
  const { sha512 } = require("@noble/hashes/sha512");
  const bs58Ethers = require("ethers");

  const derived = walletCrypto.deriveMultiChainAddresses(vectorMnemonic);
  assert.equal(derived.EVM_SHARED, HDNodeWallet.fromPhrase(vectorMnemonic, "", "m/44'/60'/0'/0/0").address);
  assert.ok(derived.BTC_SEGWIT.startsWith("bc1q"));
  assert.ok(derived.TRON_TRC20.startsWith("T"));
  assert.ok(derived.EQX_NATIVE.startsWith("E"));

  // Independent SLIP-0010 Ed25519 verification for Solana m/44'/501'/0'/0'
  const seed = mnemonicToSeedSync(vectorMnemonic);
  let node = hmac(sha512, new TextEncoder().encode("ed25519 seed"), seed);
  let key = node.slice(0, 32);
  let cc = node.slice(32, 64);
  for (const idx of [44, 501, 0, 0]) {
    const data = new Uint8Array(37);
    data[0] = 0x00;
    data.set(key, 1);
    const h = (idx | 0x80000000) >>> 0;
    data[33] = (h >>> 24) & 0xff;
    data[34] = (h >>> 16) & 0xff;
    data[35] = (h >>> 8) & 0xff;
    data[36] = h & 0xff;
    const child = hmac(sha512, cc, data);
    key = child.slice(0, 32);
    cc = child.slice(32, 64);
  }
  const expectedSol = bs58Ethers.encodeBase58(ed25519.getPublicKey(key));
  assert.equal(derived.SOLANA_SPL, expectedSol);

  // Verify qr.js + ui-patch.js + auth.js integration
  const elements = new Map();
  const makeEl = (id, init = {}) => {
    const el = Object.assign({ id, value: "", textContent: "", innerHTML: "", disabled: false, placeholder: "", style: {} }, init);
    if (id === "depQrCanvas") {
      el.width = 96;
      el.height = 96;
      el.getContext = () => ({ fillStyle: "", fillRect: () => {} });
    }
    elements.set(id, el);
    return el;
  };
  makeEl("depAsset", { value: "USDT" });
  makeEl("depChain", { value: "0" });
  makeEl("depVaultTitle");
  makeEl("depAddressBox");
  makeEl("depRpcEndpointLabel");
  makeEl("depMinAmtInfo");
  makeEl("depConfInfo");
  makeEl("depMinNotice");
  makeEl("depQrCanvas");
  makeEl("tabBtnDep");
  makeEl("wdrAsset", { value: "USDT" });
  makeEl("wdrChain", { value: "0" });

  const storage = new Map();
  const chainMatrix = {
    USDT: [
      { id: "BEP20", name: "BNB Smart Chain (BEP20)", chainHex: "0x38", prefix: "0x", fee: 0.25 },
      { id: "TRC20", name: "TRON (TRC20)", chainHex: "tron", prefix: "T", fee: 1.0 },
      { id: "SOL_SPL", name: "Solana (SPL)", chainHex: "solana", prefix: "", fee: 0.1 },
    ],
    BTC: [{ id: "BTC", name: "Bitcoin (Bech32)", chainHex: "btc", prefix: "bc1q", fee: 0.0001 }],
    EQX: [{ id: "EQX_9333", name: "Equinox L1", chainHex: "0x2475", prefix: "E", fee: 0.001 }],
  };

  const context = {
    EQX_WALLET_CRYPTO: walletCrypto,
    CHAIN_MATRIX: chainMatrix,
    S: { addr: "", derivedAddresses: null, height: 1, finalized: 0, eqx: 0, usdt: 0, btc: 0, bnb: 0, eth: 0, sol: 0 },
    localStorage: {
      getItem: (k) => storage.get(k) || null,
      setItem: (k, v) => storage.set(k, v),
    },
    document: {
      getElementById: (id) => elements.get(id) || null,
    },
    crypto: globalThis.crypto,
    addEventListener: () => {},
    getAssetBalance: () => 0,
    updateAllUI: () => {},
    showToast: () => {},
  };
  context.window = context;

  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../src/js/qr.js"), "utf8"), context);
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../src/js/auth.js"), "utf8"), context);
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../src/js/ui-patch.js"), "utf8"), context);

  // Public EQX address must never synthesize external addresses
  assert.equal(context.EQX_QR.deriveAccountAddresses("Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx"), null);

  // When locked (derivedAddresses === null), external deposit tab/address box must be disabled
  elements.get("depAsset").value = "BTC";
  elements.get("depChain").value = "0";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").value, "");
  assert.equal(elements.get("depAddressBox").disabled, true);
  assert.equal(elements.get("tabBtnDep").disabled, true);

  // Unlock wallet from BIP-39 phrase and verify displayed deposit addresses match derived keys
  const recovered = await context.EQX_AUTH.recoverAccount(vectorMnemonic, "wallet-password-123");
  assert.equal(recovered.ok, true);
  context.S.addr = recovered.wallet.address;
  context.S.derivedAddresses = recovered.wallet.derivedAddresses;

  // BTC Bech32
  elements.get("depAsset").value = "BTC";
  elements.get("depChain").value = "0";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").disabled, false);
  assert.equal(elements.get("tabBtnDep").disabled, false);
  assert.equal(elements.get("depAddressBox").value, derived.BTC_SEGWIT);
  assert.equal(context.EQX_QR.verifyChainAddressStrict(chainMatrix.BTC[0], elements.get("depAddressBox").value).valid, true);

  // EVM (BEP20)
  elements.get("depAsset").value = "USDT";
  elements.get("depChain").value = "0";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").value, derived.EVM_SHARED);

  // TRON (TRC20)
  elements.get("depChain").value = "1";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").value, derived.TRON_TRC20);
  assert.equal(context.EQX_QR.verifyChainAddressStrict(chainMatrix.USDT[1], elements.get("depAddressBox").value).valid, true);

  // Solana (SPL)
  elements.get("depChain").value = "2";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").value, derived.SOLANA_SPL);
  assert.equal(context.EQX_QR.verifyChainAddressStrict(chainMatrix.USDT[2], elements.get("depAddressBox").value).valid, true);

  // Equinox Native (EQX)
  elements.get("depAsset").value = "EQX";
  elements.get("depChain").value = "0";
  context.onDepositChainChange();
  assert.equal(elements.get("depAddressBox").value, derived.EQX_NATIVE);
  assert.equal(context.EQX_QR.verifyChainAddressStrict(chainMatrix.EQX[0], elements.get("depAddressBox").value).valid, true);
});
