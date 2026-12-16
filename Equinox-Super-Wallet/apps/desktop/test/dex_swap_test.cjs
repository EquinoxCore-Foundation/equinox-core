const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const desktopRoot = path.resolve(__dirname, "..");

function loadDexSwapContext() {
  const context = {
    window: null,
    S: {
      addr: "teqx1desktoptestaddress0000000000",
      eqx: 50000,
      usdt: 25000,
    },
    EQX_NETWORK: {
      rpcUrl: "http://127.0.0.1:19333",
    },
    showToast: () => {},
  };
  context.window = context;
  vm.runInNewContext(
    fs.readFileSync(path.join(desktopRoot, "src/js/dex-swap.js"), "utf8"),
    context,
  );
  return context.EQX_DEX_SWAP;
}

test("desktop index.html exposes Dynamic Fee Tiers, Programmable Hooks, and Liquidity Management in Module 05", () => {
  const html = fs.readFileSync(
    path.join(desktopRoot, "src/index.html"),
    "utf8",
  );
  assert.ok(html.includes('id="dex-tab-fees"'));
  assert.ok(html.includes('id="dex-tab-hooks"'));
  assert.ok(html.includes('id="dex-tab-liquidity"'));
  assert.ok(html.includes('id="dexFeeTierSelect"'));
  assert.ok(html.includes('id="dexActiveHookSelect"'));
  assert.ok(html.includes('src="js/dex-swap.js"'));
});

test("EQX_DEX_SWAP computes dynamic fee escalation, 3-way split, and programmable hook guards", () => {
  const dex = loadDexSwapContext();
  const pool = dex.state.pools[0];

  // Dynamic fee tier escalates from 3 bps (stable) -> 30 bps (standard) -> 90 bps (high impact/vol)
  assert.equal(
    dex.computeEffectiveFeeBps(
      { base_fee_bps: 3, dynamic_enabled: true, volatility_ema_bps: 0 },
      100,
      100000,
      0,
    ),
    3,
  );
  assert.equal(
    dex.computeEffectiveFeeBps(
      { base_fee_bps: 3, dynamic_enabled: true, volatility_ema_bps: 50 },
      5000,
      100000,
      50,
    ),
    90,
  );

  // Standard quote check with 3-way split (50% / 33.33% / 16.67%)
  const stdQuote = dex.evaluateLocalQuote(pool, "EQX", 100, "standard", "teqx1a");
  assert.equal(stdQuote.allowed, true);
  assert.equal(stdQuote.effective_fee_bps, 30);
  const splitSum = stdQuote.lp_fee + stdQuote.builder_fee + stdQuote.founder_fee;
  assert.ok(Math.abs(splitSum - stdQuote.total_fee) < 1e-9);

  // Built-in anti_whale_2pct blocks > 2% price impact
  const whaleQuote = dex.evaluateLocalQuote(
    pool,
    "EQX",
    2000,
    "anti_whale_2pct",
    "teqx1a",
  );
  assert.equal(whaleQuote.allowed, false);
  assert.match(whaleQuote.revert_reason, /anti_whale_2pct/);

  // Custom programmable hook with cashback rebate
  dex.state.hooks.push({
    hook_id: "@builder.eqx",
    pool_id: "EQX_USDT",
    phase: "after_swap",
    enabled: true,
    rules: [{ type: "protocol_cashback_bps", rebate_bps: 1500 }],
  });
  const rebateQuote = dex.evaluateLocalQuote(
    pool,
    "EQX",
    100,
    "@builder.eqx",
    "teqx1a",
  );
  assert.equal(rebateQuote.allowed, true);
  assert.ok(rebateQuote.rebate > 0);
});
