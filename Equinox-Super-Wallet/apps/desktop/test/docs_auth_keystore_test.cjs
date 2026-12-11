const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const repoRoot = path.resolve(__dirname, "../../../..");

function loadDocsAuthContext() {
  const storage = new Map();
  const context = {
    crypto: globalThis.crypto,
    TextEncoder,
    TextDecoder,
    localStorage: {
      getItem: (k) => storage.get(k) || null,
      setItem: (k, v) => storage.set(k, v),
    },
    window: null,
  };
  context.window = context;

  vm.runInNewContext(
    fs.readFileSync(path.join(repoRoot, "docs/js/qr.js"), "utf8"),
    context,
  );
  vm.runInNewContext(
    fs.readFileSync(path.join(repoRoot, "docs/js/auth.js"), "utf8"),
    context,
  );
  return { auth: context.EQX_AUTH, storage };
}

test("docs/index.html displays PBKDF2-SHA256 (600k) + AES-256-GCM Keystore label", () => {
  const html = fs.readFileSync(path.join(repoRoot, "docs/index.html"), "utf8");
  assert.ok(html.includes("PBKDF2-SHA256 (600k) + AES-256-GCM Keystore"));
  assert.equal(html.includes("Argon2id + AES-256-GCM Keystore"), false);
});

test("docs/js/auth.js uses PBKDF2-SHA256 (600k) + AES-256-GCM and rejects wrong password or tampered ciphertext", async () => {
  const { auth } = loadDocsAuthContext();
  const seed =
    "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
  const password = "Strong#Password2026";
  const address = "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx";

  const payload1 = await auth.encryptSeedWithPassword(seed, password, address);
  const payload2 = await auth.encryptSeedWithPassword(seed, password, address);
  assert.equal(payload1.includes(seed), false);

  const env1 = JSON.parse(payload1);
  const env2 = JSON.parse(payload2);
  assert.equal(env1.v, 2);
  assert.equal(env1.kdf, "PBKDF2-SHA256");
  assert.equal(env1.iterations, 600000);
  assert.equal(env1.cipher, "AES-256-GCM");
  assert.equal(env1.salt.length, 32); // 16 random bytes
  assert.equal(env1.iv.length, 24); // 12 random bytes
  assert.notEqual(env1.salt, env2.salt);
  assert.notEqual(env1.iv, env2.iv);
  assert.notEqual(env1.ct, env2.ct);

  // Roundtrip decryption succeeds with exact password and addressSalt
  const decrypted = await auth.decryptSeedWithPassword(payload1, password, address);
  assert.equal(decrypted, seed);

  // Wrong password fails AES-GCM AEAD verification
  await assert.rejects(
    auth.decryptSeedWithPassword(payload1, "Wrong#Password2026", address),
    /Keystore decryption failed/,
  );

  // Wrong AAD (addressSalt) fails AES-GCM AEAD verification
  await assert.rejects(
    auth.decryptSeedWithPassword(payload1, password, "EHBT5KA6437jqZhNR3GwpB8tQpBcwoonjq"),
    /Keystore decryption failed/,
  );

  // Tampered ciphertext / GCM auth tag fails verification
  const tamperedCt = Object.assign({}, env1);
  const flippedChar = tamperedCt.ct[0] === "0" ? "1" : "0";
  tamperedCt.ct = flippedChar + tamperedCt.ct.slice(1);
  await assert.rejects(
    auth.decryptSeedWithPassword(JSON.stringify(tamperedCt), password, address),
    /Keystore decryption failed/,
  );

  // Tampered IV fails verification
  const tamperedIv = Object.assign({}, env1);
  const flippedIvChar = tamperedIv.iv[0] === "0" ? "1" : "0";
  tamperedIv.iv = flippedIvChar + tamperedIv.iv.slice(1);
  await assert.rejects(
    auth.decryptSeedWithPassword(JSON.stringify(tamperedIv), password, address),
    /Keystore decryption failed/,
  );
});

test("docs/js/auth.js registerAccount and verifyLogin enforce AES-GCM keystore integrity", async () => {
  const { auth, storage } = loadDocsAuthContext();
  const chal = auth.generateFreshSeedAndChallenge();
  const password = "WebKeystore#2026";
  const pin = "654321";

  const created = await auth.registerAccount("Web Vault", password, pin, chal.expectedWord);
  assert.equal(created.ok, true);

  const okLogin = await auth.verifyLogin(created.wallet.address, password, pin);
  assert.equal(okLogin.ok, true);

  const badLogin = await auth.verifyLogin(created.wallet.address, "WrongPass#2026", pin);
  assert.equal(badLogin.ok, false);

  // Reset rate-limiter backoff for the tampered ciphertext check
  auth.backoffUntilMs = 0;
  auth.failedAttempts = 0;

  // Tamper stored encryptedSeedHex in localStorage and confirm login rejects
  const stored = JSON.parse(storage.get(auth.storageKey));
  const idx = stored.findIndex((w) => w.address === created.wallet.address);
  const env = JSON.parse(stored[idx].encryptedSeedHex);
  env.ct = (env.ct[0] === "a" ? "b" : "a") + env.ct.slice(1);
  stored[idx].encryptedSeedHex = JSON.stringify(env);
  storage.set(auth.storageKey, JSON.stringify(stored));

  const tamperedLogin = await auth.verifyLogin(created.wallet.address, password, pin);
  assert.equal(tamperedLogin.ok, false);
  assert.match(tamperedLogin.msg, /Keystore decryption failed/);
});
