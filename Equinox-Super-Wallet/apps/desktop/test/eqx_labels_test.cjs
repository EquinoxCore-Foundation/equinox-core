const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const repoRoot = path.resolve(__dirname, "../../../..");
const labelsModule = require(path.join(
  repoRoot,
  "Equinox-Super-Wallet/apps/desktop/src/js/eqx-labels.js"
));

test("eqx-labels.js loads config/labels.json and renders verified badges safely", () => {
  const raw = fs.readFileSync(path.join(repoRoot, "config/labels.json"), "utf8");
  const doc = JSON.parse(raw);

  const store = labelsModule.createStore();
  assert.equal(store.ingestDocument(doc, "config/labels.json"), true);

  const faucet = doc.labels.find((e) => e.label === "Testnet Faucet");
  assert.ok(faucet, "Testnet Faucet placeholder must exist");
  const faucetBadge = store.renderBadgeHtml(faucet.address, "testnet");
  assert.ok(faucetBadge.includes("Testnet Faucet"));
  assert.ok(faucetBadge.includes("eqx-lbl-faucet"));

  const timelock = doc.labels.find((e) => e.label === "Genesis Timelock Vault");
  assert.ok(timelock, "Genesis Timelock Vault placeholder must exist");
  const timelockHtml = store.renderAddressHtml(timelock.address, "mainnet");
  assert.ok(timelockHtml.includes(timelock.address));
  assert.ok(timelockHtml.includes("Genesis Timelock Vault"));

  // Unmatched address renders normally without badge
  const unknownHtml = store.renderAddressHtml("EUnknownAddress1234567890", "mainnet");
  assert.ok(unknownHtml.includes("EUnknownAddress1234567890"));
  assert.equal(unknownHtml.includes("eqx-label-badge"), false);
});

test("eqx-labels.js gracefully falls back when fetch fails or returns invalid data", async () => {
  const store = labelsModule.createStore();
  const result = await store.load({
    urls: ["http://127.0.0.1:1/api/v1/labels"],
    fetchFn: async () => {
      throw new Error("Connection refused");
    },
  });
  assert.equal(result.loaded, false);
  assert.deepEqual(result.entries, []);

  // Even without loaded labels, renderAddressHtml renders the address cleanly without crashing
  const fallbackHtml = store.renderAddressHtml("teqxFallbackAddr123", "testnet");
  assert.ok(fallbackHtml.includes("teqxFallbackAddr123"));
  assert.equal(fallbackHtml.includes("eqx-label-badge"), false);
});
