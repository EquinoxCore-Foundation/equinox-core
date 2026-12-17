// File: js/dex-swap.js — Dynamic Fee Tiers, Programmable Hooks & Liquidity Management for Equinox Super Wallet
(function () {
  "use strict";

  var ATOMIC = 100000000;
  var BPS_DENOM = 10000;
  var TIERS = {
    stable: { name: "stable", bps: 3, label: "Stable (0.03% / 3 bps)" },
    standard: { name: "standard", bps: 30, label: "Standard (0.30% / 30 bps)" },
    high_volatility: { name: "high_volatility", bps: 90, label: "High Volatility (0.90% / 90 bps)" }
  };

  function getRpcUrl() {
    if (window.EQX_NETWORK && window.EQX_NETWORK.rpcUrl) {
      return window.EQX_NETWORK.rpcUrl;
    }
    return "http://127.0.0.1:19333";
  }

  function getTraderAddr() {
    if (typeof S !== "undefined" && S && S.addr) return String(S.addr);
    return "";
  }

  function toAtomicStr(val) {
    var num = Number(val) || 0;
    if (num <= 0) return "0";
    return String(Math.floor(num * ATOMIC));
  }

  function fromAtomic(raw) {
    var n = Number(raw || 0);
    if (!isFinite(n)) return 0;
    return n / ATOMIC;
  }

  async function rpc(method, params) {
    var res = await fetch(getRpcUrl(), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: Date.now(),
        method: method,
        params: params || {}
      })
    });
    if (!res.ok) throw new Error("HTTP " + res.status);
    var json = await res.json();
    if (json.error) {
      throw new Error(json.error.message || JSON.stringify(json.error));
    }
    return json.result;
  }

  function computeEffectiveFeeBps(feeCfg, amountIn, reserveIn, mempoolCount) {
    if (!feeCfg.dynamic_enabled || reserveIn <= 0) return feeCfg.base_fee_bps;
    var impactBps = Math.min(5000, Math.floor((amountIn * BPS_DENOM) / reserveIn));
    var score =
      feeCfg.base_fee_bps +
      Math.floor(impactBps / 10) +
      Math.floor((feeCfg.volatility_ema_bps || 0) / 5) +
      Math.floor(Math.min(200, mempoolCount || 0) / 10);
    if (score <= 15 && feeCfg.base_fee_bps === 3) return 3;
    if (score >= 60) return 90;
    if (feeCfg.base_fee_bps === 90) return 90;
    return 30;
  }

  var state = {
    nodeLive: false,
    selectedPoolId: "EQX_USDT",
    activeHookId: "standard",
    slippagePct: 1.5,
    pools: [
      {
        pool_id: "EQX_USDT",
        token_a: "EQX",
        token_b: "USDT",
        reserve_a_atomic: String(100000 * ATOMIC),
        reserve_b_atomic: String(50000 * ATOMIC),
        total_lp_shares: String(7071067811865),
        provider_lp_shares_atomic: String(5000 * ATOMIC),
        provider_lock_until_height: 0,
        provider_lp_locked: false,
        fee_tier: {
          tier_name: "standard",
          mode: "dynamic",
          dynamic_enabled: true,
          base_fee_bps: 30,
          effective_fee_bps: 30,
          volatility_ema_bps: 0
        },
        accrued_fees: {
          lp_fees_a_atomic: "0",
          lp_fees_b_atomic: "0"
        },
        swap_count: 0,
        auto_dca_count: 0
      }
    ],
    hooks: [],
    logs: [],
    lastQuote: null
  };

  function getPool(poolId) {
    var pid = poolId || state.selectedPoolId;
    for (var i = 0; i < state.pools.length; i++) {
      if (state.pools[i].pool_id === pid) return state.pools[i];
    }
    return state.pools[0];
  }

  function evaluateLocalQuote(pool, inputToken, amountIn, hookId, trader) {
    var normIn = (inputToken || "EQX").toUpperCase();
    var isA = normIn === pool.token_a;
    var resIn = fromAtomic(isA ? pool.reserve_a_atomic : pool.reserve_b_atomic);
    var resOut = fromAtomic(isA ? pool.reserve_b_atomic : pool.reserve_a_atomic);
    var outToken = isA ? pool.token_b : pool.token_a;

    if (amountIn <= 0 || resIn <= 0 || resOut <= 0) {
      return {
        allowed: false,
        revert_reason: "Invalid amount or empty pool reserves",
        output: 0,
        effective_fee_bps: pool.fee_tier.base_fee_bps,
        total_fee: 0,
        lp_fee: 0,
        builder_fee: 0,
        founder_fee: 0,
        rebate: 0,
        price_impact_bps: 0,
        reserve_drain_bps: 0,
        events: []
      };
    }

    var feeBps = computeEffectiveFeeBps(pool.fee_tier, amountIn, resIn, 0);
    var events = [];
    var revertReason = null;
    var rebateBps = 0;

    if (hookId === "auto_dca") events.push("hook:auto_dca:recurring_micro_swap");
    if (hookId && hookId.charAt(0) === "@") events.push("hook:custom_handle:" + hookId);

    var tradeSizeBps = Math.floor((amountIn * BPS_DENOM) / resIn);
    for (var i = 0; i < state.hooks.length; i++) {
      var h = state.hooks[i];
      if (!h.enabled || h.pool_id !== pool.pool_id) continue;
      if (h.hook_id.charAt(0) === "@" && h.hook_id !== hookId) continue;
      for (var j = 0; j < (h.rules || []).length; j++) {
        var r = h.rules[j];
        if (r.type === "max_trade_size_bps" && tradeSizeBps > Number(r.max_pool_bps || 10000)) {
          revertReason = "Hook '" + h.hook_id + "' rejected whale trade (" + tradeSizeBps + " bps)";
        } else if (r.type === "address_denylist" && trader && (r.addresses || []).indexOf(trader) !== -1) {
          revertReason = "Hook '" + h.hook_id + "' denied trader";
        } else if (r.type === "address_allowlist" && (!trader || (r.addresses || []).indexOf(trader) === -1)) {
          revertReason = "Hook '" + h.hook_id + "' requires allowlisted trader";
        } else if (r.type === "fee_surcharge_bps") {
          feeBps = Math.max(3, Math.min(90, feeBps + Number(r.delta_bps || 0)));
        } else if (r.type === "protocol_cashback_bps") {
          rebateBps += Number(r.rebate_bps || 0);
        } else if (r.type === "emit_event") {
          events.push(h.phase + ":" + h.hook_id + ":" + r.tag);
        }
      }
    }

    var inputAfterFee = amountIn * (BPS_DENOM - feeBps);
    var outAmt = (inputAfterFee * resOut) / (resIn * BPS_DENOM + inputAfterFee);
    var spotBefore = resOut / resIn;
    var spotAfter = (resOut - outAmt) / (resIn + amountIn);
    var impactBps = spotBefore > 0 ? Math.floor((Math.abs(spotAfter - spotBefore) / spotBefore) * BPS_DENOM) : 0;
    var drainBps = resOut > 0 ? Math.floor((outAmt * BPS_DENOM) / resOut) : 0;

    if (!revertReason && drainBps > 500) {
      revertReason = "Anti-Whale circuit breaker: swap drains " + drainBps + " bps (> 500 bps max)";
    }
    if (!revertReason && hookId === "anti_whale_2pct" && impactBps > 200) {
      revertReason = "Hook 'anti_whale_2pct' rejected swap: price impact " + impactBps + " bps > 200 bps";
    }
    for (var k = 0; !revertReason && k < state.hooks.length; k++) {
      var hk = state.hooks[k];
      if (!hk.enabled || hk.pool_id !== pool.pool_id) continue;
      for (var m = 0; m < (hk.rules || []).length; m++) {
        var rk = hk.rules[m];
        if (rk.type === "max_slippage_bps" && impactBps > Number(rk.max_bps || 10000)) {
          revertReason = "Hook '" + hk.hook_id + "' rejected slippage (" + impactBps + " bps > " + rk.max_bps + " bps)";
        } else if (rk.type === "circuit_breaker_bps" && impactBps > Number(rk.max_price_move_bps || 10000)) {
          revertReason = "CircuitBreaker '" + hk.hook_id + "' reverted swap";
        }
      }
    }

    var totalFee = (amountIn * feeBps) / BPS_DENOM;
    var lpFee = (totalFee * 5000) / BPS_DENOM;
    var builderFee = (totalFee * 3333) / BPS_DENOM;
    var founderFee = Math.max(0, totalFee - lpFee - builderFee);
    var rebate = (totalFee * rebateBps) / BPS_DENOM;

    return {
      allowed: !revertReason,
      revert_reason: revertReason,
      input_token: normIn,
      output_token: outToken,
      output: outAmt,
      effective_fee_bps: feeBps,
      total_fee: totalFee,
      lp_fee: lpFee,
      builder_fee: builderFee,
      founder_fee: founderFee,
      rebate: rebate,
      price_impact_bps: impactBps,
      reserve_drain_bps: drainBps,
      events: events
    };
  }

  async function syncFromNode() {
    var trader = getTraderAddr();
    try {
      var poolsRes = await rpc("eqx_listPools", trader ? { provider: trader } : {});
      if (poolsRes && Array.isArray(poolsRes.pools) && poolsRes.pools.length > 0) {
        state.pools = poolsRes.pools;
        if (!state.pools.some(function (p) { return p.pool_id === state.selectedPoolId; })) {
          state.selectedPoolId = state.pools[0].pool_id;
        }
      }
      var hooksRes = await rpc("eqx_listSwapHooks", { pool_id: state.selectedPoolId });
      if (hooksRes && Array.isArray(hooksRes.hooks)) {
        state.hooks = hooksRes.hooks;
      }
      var logsRes = await rpc("eqx_getSwapHookLogs", { pool_id: state.selectedPoolId, limit: 15 });
      if (logsRes && Array.isArray(logsRes.logs)) {
        state.logs = logsRes.logs;
      }
      state.nodeLive = true;
    } catch (_) {
      state.nodeLive = false;
    }
    renderAll();
    await refreshQuote();
  }

  async function refreshQuote() {
    var dirEl = document.getElementById("swpDirection");
    var inputEl = document.getElementById("swpInput");
    var outEl = document.getElementById("swpQuoteOut");
    if (!dirEl || !inputEl || !outEl) return;

    var parts = (dirEl.value || "EQX_USDT").split("_");
    var fromSym = parts[0] || "EQX";
    var toSym = parts[1] || "USDT";
    var amt = parseFloat(inputEl.value) || 0;
    var pool = getPool(state.selectedPoolId);

    var matchesPool =
      pool &&
      ((pool.token_a === fromSym && pool.token_b === toSym) ||
        (pool.token_b === fromSym && pool.token_a === toSym));

    if (!matchesPool) {
      state.lastQuote = null;
      return;
    }

    var hookId = state.activeHookId;
    if (hookId === "@handle") {
      var hIn = document.getElementById("dexCustomHookInput");
      hookId = hIn && hIn.value.trim() ? hIn.value.trim() : "standard";
    }

    if (state.nodeLive && amt > 0) {
      try {
        var q = await rpc("eqx_getDexQuote", {
          pool_id: pool.pool_id,
          input_token: fromSym,
          amount_in_atomic: toAtomicStr(amt),
          hook_id: hookId,
          trader: getTraderAddr()
        });
        state.lastQuote = {
          live: true,
          pool_id: q.pool_id,
          allowed: q.allowed,
          revert_reason: q.revert_reason,
          input_token: q.input_token,
          output_token: q.output_token,
          output: fromAtomic(q.estimated_output_atomic),
          effective_fee_bps: q.effective_fee_bps,
          total_fee: fromAtomic(q.total_fee_atomic),
          lp_fee: fromAtomic(q.fee_split && q.fee_split.lp_fee_atomic),
          builder_fee: fromAtomic(q.fee_split && q.fee_split.builder_fee_atomic),
          founder_fee: fromAtomic(q.fee_split && q.fee_split.founder_fee_atomic),
          rebate: fromAtomic(q.rebate_atomic),
          price_impact_bps: q.price_impact_bps,
          reserve_drain_bps: q.reserve_drain_bps,
          events: q.emitted_events || []
        };
        renderQuoteMeta();
        outEl.innerText = state.lastQuote.output.toFixed(6) + " " + toSym;
        return;
      } catch (_) {}
    }

    state.lastQuote = evaluateLocalQuote(pool, fromSym, amt, hookId, getTraderAddr());
    state.lastQuote.pool_id = pool.pool_id;
    state.lastQuote.live = false;
    outEl.innerText = state.lastQuote.output.toFixed(6) + " " + toSym;
    renderQuoteMeta();
  }

  function renderQuoteMeta() {
    var box = document.getElementById("dexQuoteBreakdown");
    var badge = document.getElementById("dexSwapFeeBadge");
    var pool = getPool(state.selectedPoolId);
    if (badge && pool && pool.fee_tier) {
      badge.textContent =
        pool.fee_tier.effective_fee_bps +
        " BPS (" +
        (pool.fee_tier.dynamic_enabled ? "DYNAMIC" : "STATIC") +
        ")";
    }
    if (!box) return;
    var q = state.lastQuote;
    if (!q) {
      box.innerHTML = '<span style="color:var(--muted);">Cross-chain / reference route</span>';
      return;
    }
    var statusHtml = q.allowed
      ? '<span style="color:var(--success);">Hooks Passed ✓</span>'
      : '<span style="color:var(--error);">Reverted: ' + escapeHtml(q.revert_reason || "Blocked") + "</span>";
    box.innerHTML =
      '<div class="kv-row"><span>Effective Fee</span><span>' +
      q.effective_fee_bps +
      " bps (" +
      (q.effective_fee_bps / 100).toFixed(2) +
      "%) • " +
      q.total_fee.toFixed(6) +
      " " +
      escapeHtml(q.input_token) +
      "</span></div>" +
      '<div class="kv-row"><span>3-Way Split (LP / Builder / Founder)</span><span>' +
      q.lp_fee.toFixed(4) +
      " / " +
      q.builder_fee.toFixed(4) +
      " / " +
      q.founder_fee.toFixed(4) +
      "</span></div>" +
      '<div class="kv-row"><span>Impact / Pool Drain</span><span>' +
      (q.price_impact_bps / 100).toFixed(2) +
      "% • " +
      (q.reserve_drain_bps / 100).toFixed(2) +
      "% drain</span></div>" +
      '<div class="kv-row"><span>Hook Evaluation</span>' +
      statusHtml +
      "</div>";
  }

  function renderAll() {
    var statusEl = document.getElementById("dexNodeStatusPill");
    if (statusEl) {
      statusEl.textContent = state.nodeLive ? "TESTNET DEX LIVE (9333)" : "LOCAL AMM PREVIEW";
      statusEl.style.color = state.nodeLive ? "var(--success)" : "var(--gold)";
    }

    var poolSel = document.getElementById("dexPoolSelect");
    if (poolSel) {
      poolSel.innerHTML = state.pools
        .map(function (p) {
          return (
            '<option value="' +
            escapeHtml(p.pool_id) +
            '"' +
            (p.pool_id === state.selectedPoolId ? " selected" : "") +
            ">" +
            escapeHtml(p.pool_id + " (" + p.token_a + "/" + p.token_b + ") • " + p.fee_tier.effective_fee_bps + " bps") +
            "</option>"
          );
        })
        .join("");
    }

    var pool = getPool(state.selectedPoolId);
    if (pool) {
      var tierSel = document.getElementById("dexFeeTierSelect");
      var dynChk = document.getElementById("dexDynamicFeeToggle");
      if (tierSel) tierSel.value = pool.fee_tier.tier_name || "standard";
      if (dynChk) dynChk.checked = !!pool.fee_tier.dynamic_enabled;

      var lpInfoEl = document.getElementById("dexLpStats");
      if (lpInfoEl) {
        lpInfoEl.innerHTML =
          '<div class="kv-row"><span>' + escapeHtml(pool.token_a) + " Reserve</span><span>" + fromAtomic(pool.reserve_a_atomic).toLocaleString(undefined, { maximumFractionDigits: 4 }) + " " + escapeHtml(pool.token_a) + "</span></div>" +
          '<div class="kv-row"><span>' + escapeHtml(pool.token_b) + " Reserve</span><span>" + fromAtomic(pool.reserve_b_atomic).toLocaleString(undefined, { maximumFractionDigits: 4 }) + " " + escapeHtml(pool.token_b) + "</span></div>" +
          '<div class="kv-row"><span>Total LP Shares</span><span>' + escapeHtml(String(pool.total_lp_shares || "0")) + "</span></div>" +
          '<div class="kv-row"><span>Your LP Shares</span><span style="color:var(--success);">' + escapeHtml(String(pool.provider_lp_shares_atomic || "0")) + (pool.provider_lp_locked ? " (Locked #" + pool.provider_lock_until_height + ")" : "") + "</span></div>";
      }
    }

    var hooksList = document.getElementById("dexHooksList");
    if (hooksList) {
      if (state.hooks.length === 0) {
        hooksList.innerHTML = '<div style="color:var(--muted);font-size:12px;">No custom hooks registered on this pool yet.</div>';
      } else {
        hooksList.innerHTML = state.hooks
          .map(function (h) {
            return (
              '<div class="inv-card" style="padding:10px;margin-bottom:8px;">' +
              '<div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">' +
              '<div><strong style="font-size:12.5px;">' + escapeHtml(h.name) + '</strong><div style="font-size:11px;color:var(--muted);">' + escapeHtml(h.hook_id + " • " + h.phase + " • Runs: " + (h.execution_count || 0)) + "</div></div>" +
              '<div style="display:flex;gap:6px;">' +
              '<button class="pct-btn" data-hook-action="toggle" data-hook-id="' + escapeHtml(h.hook_id) + '" data-hook-next="' + (!h.enabled ? "1" : "0") + '">' + (h.enabled ? "Disable" : "Enable") + "</button>" +
              '<button class="del-btn" data-hook-action="remove" data-hook-id="' + escapeHtml(h.hook_id) + '">Remove</button>' +
              "</div></div></div>"
            );
          })
          .join("");
      }
      if (!hooksList.dataset.eqxHookBound) {
        hooksList.dataset.eqxHookBound = "1";
        hooksList.addEventListener("click", function (ev) {
          var btn = ev.target && ev.target.closest ? ev.target.closest("button[data-hook-action]") : null;
          if (!btn) return;
          var action = btn.getAttribute("data-hook-action");
          var hid = btn.getAttribute("data-hook-id");
          if (!hid) return;
          if (action === "toggle") {
            EQX_DEX_SWAP.toggleHook(hid, btn.getAttribute("data-hook-next") === "1");
          } else if (action === "remove") {
            EQX_DEX_SWAP.removeHook(hid);
          }
        });
      }
    }

    var hookSel = document.getElementById("dexActiveHookSelect");
    if (hookSel) {
      var opts = [
        '<option value="standard">standard (Default)</option>',
        '<option value="anti_whale_2pct">anti_whale_2pct (Max 2% Impact)</option>',
        '<option value="auto_dca">auto_dca (Recurring Micro-Swap)</option>',
        '<option value="@handle">@handle.eqx (Custom Handle)</option>'
      ];
      state.hooks.forEach(function (h) {
        if (h.enabled) {
          opts.push('<option value="' + escapeHtml(h.hook_id) + '">' + escapeHtml(h.name + " (" + h.hook_id + ")") + "</option>");
        }
      });
      hookSel.innerHTML = opts.join("");
      hookSel.value = state.activeHookId;
    }

    renderQuoteMeta();
  }

  function escapeHtml(s) {
    return String(s)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  async function applyFeeTier() {
    var tierEl = document.getElementById("dexFeeTierSelect");
    var dynEl = document.getElementById("dexDynamicFeeToggle");
    var tier = tierEl ? tierEl.value : "standard";
    var dynamicEnabled = dynEl ? !!dynEl.checked : true;
    var pool = getPool(state.selectedPoolId);

    if (state.nodeLive) {
      try {
        await rpc("eqx_setPoolFeeTier", {
          pool_id: pool.pool_id,
          tier: tier,
          dynamic_enabled: dynamicEnabled
        });
        await syncFromNode();
        if (typeof showToast === "function") showToast("Updated " + pool.pool_id + " fee tier to " + tier);
        return;
      } catch (e) {
        if (typeof showToast === "function") showToast("Fee tier error: " + e.message);
        return;
      }
    }

    var cfg = TIERS[tier] || TIERS.standard;
    pool.fee_tier.tier_name = cfg.name;
    pool.fee_tier.base_fee_bps = cfg.bps;
    pool.fee_tier.effective_fee_bps = cfg.bps;
    pool.fee_tier.dynamic_enabled = dynamicEnabled;
    pool.fee_tier.mode = dynamicEnabled ? "dynamic" : "static";
    renderAll();
    await refreshQuote();
    if (typeof showToast === "function") showToast("Updated fee tier: " + cfg.label);
  }

  async function registerHook() {
    var name = (document.getElementById("dexHookName")?.value || "").trim();
    var phase = document.getElementById("dexHookPhase")?.value || "before_swap";
    var ruleType = document.getElementById("dexHookRuleType")?.value || "max_slippage_bps";
    var val = (document.getElementById("dexHookRuleValue")?.value || "200").trim();
    if (!name) {
      if (typeof showToast === "function") showToast("Enter a hook name.");
      return;
    }

    var rule = { type: ruleType };
    if (ruleType === "max_slippage_bps") rule.max_bps = parseInt(val, 10) || 200;
    else if (ruleType === "max_trade_size_bps") rule.max_pool_bps = parseInt(val, 10) || 200;
    else if (ruleType === "cooldown_blocks") rule.min_blocks = parseInt(val, 10) || 3;
    else if (ruleType === "protocol_cashback_bps") rule.rebate_bps = parseInt(val, 10) || 500;
    else if (ruleType === "fee_surcharge_bps") rule.delta_bps = parseInt(val, 10) || 10;
    else if (ruleType === "circuit_breaker_bps") rule.max_price_move_bps = parseInt(val, 10) || 200;
    else if (ruleType === "emit_event") rule.tag = val || "custom_hook";

    if (state.nodeLive) {
      try {
        var res = await rpc("eqx_registerSwapHook", {
          name: name,
          pool_id: state.selectedPoolId,
          owner: getTraderAddr() || undefined,
          phase: phase,
          rules: [rule]
        });
        state.activeHookId = res.hook.hook_id;
        await syncFromNode();
        if (typeof showToast === "function") showToast("Registered hook " + res.hook.hook_id);
        return;
      } catch (e) {
        if (typeof showToast === "function") showToast("Hook error: " + e.message);
        return;
      }
    }

    var localId = "hook_" + Math.random().toString(16).slice(2, 10);
    state.hooks.push({
      hook_id: localId,
      name: name,
      pool_id: state.selectedPoolId,
      phase: phase,
      enabled: true,
      rules: [rule],
      execution_count: 0
    });
    state.activeHookId = localId;
    renderAll();
    await refreshQuote();
    if (typeof showToast === "function") showToast("Registered local hook " + localId);
  }

  async function toggleHook(hookId, enabled) {
    if (state.nodeLive) {
      try {
        await rpc("eqx_setSwapHookEnabled", { hook_id: hookId, enabled: enabled });
        await syncFromNode();
      } catch (e) {
        if (typeof showToast === "function") showToast("Hook auth required: " + (e.message || "Owner Ed25519 signature required"));
      }
      return;
    }
    state.hooks.forEach(function (h) {
      if (h.hook_id === hookId) h.enabled = enabled;
    });
    renderAll();
    await refreshQuote();
  }

  async function removeHook(hookId) {
    if (state.nodeLive) {
      try {
        await rpc("eqx_removeSwapHook", { hook_id: hookId });
        if (state.activeHookId === hookId) state.activeHookId = "standard";
        await syncFromNode();
      } catch (e) {
        if (typeof showToast === "function") showToast("Hook auth required: " + (e.message || "Owner Ed25519 signature required"));
      }
      return;
    }
    state.hooks = state.hooks.filter(function (h) { return h.hook_id !== hookId; });
    if (state.activeHookId === hookId) state.activeHookId = "standard";
    renderAll();
    await refreshQuote();
  }

  async function addLiquidity() {
    var amtA = parseFloat(document.getElementById("dexLpAmtA")?.value || "0") || 0;
    var amtB = parseFloat(document.getElementById("dexLpAmtB")?.value || "0") || 0;
    var lockH = parseInt(document.getElementById("dexLpLockHeight")?.value || "0", 10) || 0;
    if (amtA <= 0 || amtB <= 0) {
      if (typeof showToast === "function") showToast("Enter positive amounts for both pool tokens.");
      return;
    }
    var pool = getPool(state.selectedPoolId);
    if (state.nodeLive) {
      try {
        var params = {
          pool_id: pool.pool_id,
          provider: getTraderAddr(),
          amount_a_atomic: toAtomicStr(amtA),
          amount_b_atomic: toAtomicStr(amtB)
        };
        if (lockH > 0) params.lock_until_height = lockH;
        await rpc("eqx_addLiquidity", params);
        await syncFromNode();
        if (typeof showToast === "function") showToast("Liquidity added to " + pool.pool_id);
        return;
      } catch (e) {
        if (typeof showToast === "function") showToast("Add liquidity error: " + e.message);
        return;
      }
    }

    pool.reserve_a_atomic = String(Number(pool.reserve_a_atomic) + Math.floor(amtA * ATOMIC));
    pool.reserve_b_atomic = String(Number(pool.reserve_b_atomic) + Math.floor(amtB * ATOMIC));
    var minted = Math.floor(Math.sqrt(amtA * amtB) * ATOMIC);
    pool.total_lp_shares = String(Number(pool.total_lp_shares) + minted);
    pool.provider_lp_shares_atomic = String(Number(pool.provider_lp_shares_atomic || 0) + minted);
    renderAll();
    await refreshQuote();
    if (typeof showToast === "function") showToast("Supplied liquidity (+" + minted + " LP shares)");
  }

  async function removeLiquidity(pct) {
    var pool = getPool(state.selectedPoolId);
    var userShares = Number(pool.provider_lp_shares_atomic || 0);
    var burn = Math.floor((userShares * pct) / 100);
    if (burn <= 0) {
      if (typeof showToast === "function") showToast("No LP shares available to withdraw.");
      return;
    }
    if (state.nodeLive) {
      try {
        await rpc("eqx_removeLiquidity", {
          pool_id: pool.pool_id,
          provider: getTraderAddr(),
          lp_shares_atomic: String(burn)
        });
        await syncFromNode();
        if (typeof showToast === "function") showToast("Removed " + pct + "% LP from " + pool.pool_id);
        return;
      } catch (e) {
        if (typeof showToast === "function") showToast("Remove liquidity error: " + e.message);
        return;
      }
    }

    var totalShares = Math.max(1, Number(pool.total_lp_shares));
    var ratio = burn / totalShares;
    pool.reserve_a_atomic = String(Math.floor(Number(pool.reserve_a_atomic) * (1 - ratio)));
    pool.reserve_b_atomic = String(Math.floor(Number(pool.reserve_b_atomic) * (1 - ratio)));
    pool.total_lp_shares = String(totalShares - burn);
    pool.provider_lp_shares_atomic = String(userShares - burn);
    renderAll();
    await refreshQuote();
    if (typeof showToast === "function") showToast("Withdrew " + pct + "% LP shares");
  }

  async function executeSwapWithHooks() {
    var dirEl = document.getElementById("swpDirection");
    var inputEl = document.getElementById("swpInput");
    if (!dirEl || !inputEl) return;
    var parts = (dirEl.value || "EQX_USDT").split("_");
    var fromSym = parts[0] || "EQX";
    var toSym = parts[1] || "USDT";
    var amt = parseFloat(inputEl.value) || 0;
    var pool = getPool(state.selectedPoolId);

    var matchesPool =
      pool &&
      ((pool.token_a === fromSym && pool.token_b === toSym) ||
        (pool.token_b === fromSym && pool.token_a === toSym));

    if (matchesPool && state.nodeLive) {
      var hookId = state.activeHookId;
      if (hookId === "@handle") {
        var hIn = document.getElementById("dexCustomHookInput");
        hookId = hIn && hIn.value.trim() ? hIn.value.trim() : "standard";
      }
      try {
        var res = await rpc("eqx_executeSwap", {
          pool_id: pool.pool_id,
          input_token: fromSym,
          amount_in_atomic: toAtomicStr(amt),
          min_output_atomic: "1",
          hook_id: hookId,
          trader: getTraderAddr()
        });
        await syncFromNode();
        if (typeof showToast === "function") {
          showToast(
            "DEX Swapped " + amt + " " + fromSym + " -> " +
              fromAtomic(res.amount_out_atomic).toFixed(4) + " " + toSym +
              " (" + res.effective_fee_bps + " bps)"
          );
        }
        return;
      } catch (e) {
        if (typeof showToast === "function") showToast("DEX Swap reverted: " + e.message);
        return;
      }
    }

    if (matchesPool && state.lastQuote && !state.lastQuote.allowed) {
      if (typeof showToast === "function") {
        showToast("Swap blocked by hook: " + (state.lastQuote.revert_reason || "Guard triggered"));
      }
      return;
    }

    if (typeof window._baseGatewayExecuteAmmSwap === "function") {
      window._baseGatewayExecuteAmmSwap();
    }
  }

  function switchSubTab(tab) {
    ["swap", "fees", "hooks", "liquidity"].forEach(function (k) {
      var pane = document.getElementById("dex-pane-" + k);
      var btn = document.getElementById("dex-tab-" + k);
      if (pane) pane.style.display = k === tab ? "block" : "none";
      if (btn) {
        btn.classList.toggle("active", k === tab);
      }
    });
  }

  function mount() {
    if (typeof window.executeAmmSwap === "function" && !window._baseGatewayExecuteAmmSwap) {
      window._baseGatewayExecuteAmmSwap = window.executeAmmSwap;
      window.executeAmmSwap = executeSwapWithHooks;
    }
    if (typeof window.updateSwapQuoteLive === "function" && !window._dexQuotePatched) {
      var prevQuote = window.updateSwapQuoteLive;
      window.updateSwapQuoteLive = function () {
        prevQuote();
        refreshQuote();
      };
      window._dexQuotePatched = true;
    }
    renderAll();
    refreshQuote();
  }

  window.EQX_DEX_SWAP = {
    state: state,
    evaluateLocalQuote: evaluateLocalQuote,
    computeEffectiveFeeBps: computeEffectiveFeeBps,
    syncFromNode: syncFromNode,
    refreshQuote: refreshQuote,
    applyFeeTier: applyFeeTier,
    registerHook: registerHook,
    toggleHook: toggleHook,
    removeHook: removeHook,
    addLiquidity: addLiquidity,
    removeLiquidity: removeLiquidity,
    executeSwapWithHooks: executeSwapWithHooks,
    switchSubTab: switchSubTab,
    onPoolChange: function (pid) {
      state.selectedPoolId = pid;
      syncFromNode();
    },
    onHookModeChange: function (hid) {
      state.activeHookId = hid;
      var customWrap = document.getElementById("dexCustomHookWrap");
      if (customWrap) customWrap.style.display = hid === "@handle" ? "block" : "none";
      refreshQuote();
    }
  };

  if (typeof document !== "undefined") {
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", mount);
    } else {
      mount();
    }
  }
})();
