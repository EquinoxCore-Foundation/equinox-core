// File: js/ui-patch.js — Equinox Self-Custody Send/Receive & Pre-Sign Simulation Engine
// Architecture synthesized from Trust Wallet Core (TransactionPlan), Phantom (2-Step Simulation) & BlueWallet (Electrum RPC State)

var EQX_WALLET_ENGINE = {
  connState: "disconnected",
  get rpcPeers() {
    var rpc = (window.EQX_NETWORK && window.EQX_NETWORK.rpcUrl) || "http://127.0.0.1:19333";
    return [rpc];
  },
  currentPeerIdx: 0,
  inFlight: {},
  cachedUtxos: [],
  pendingPlan: null,

  clearNetworkCaches: function() {
    this.cachedUtxos = [];
    this.inFlight = {};
    this.pendingPlan = null;
    this.setConnState("disconnected");
  },

  setConnState: function(next) {
    if (this.connState === next) return;
    this.connState = next;
    var el = document.getElementById("apiFeedState");
    if (el) {
      el.style.color = next === "connected" ? "var(--success)" : "var(--gold)";
      el.textContent = next === "connected"
        ? ("Equinox Core L1 Connected (#" + S.height + " | Finalized #" + S.finalized + ") \u2713")
        : "Equinox Self-Custody Keystore Active";
    }
  },

  rpcCall: async function(method, params) {
    var key = method + ":" + JSON.stringify(params || []);
    if (this.inFlight[key]) return this.inFlight[key];
    var self = this;
    var task = (async function() {
      for (var i = 0; i < self.rpcPeers.length; i++) {
        var idx = (self.currentPeerIdx + i) % self.rpcPeers.length;
        try {
          var ctrl = new AbortController();
          var timer = setTimeout(function() { ctrl.abort(); }, 2000);
          var res = await fetch(self.rpcPeers[idx], {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ jsonrpc: "2.0", id: Date.now(), method: method, params: params || [] }),
            signal: ctrl.signal
          });
          clearTimeout(timer);
          if (res.ok) {
            var j = await res.json();
            if (j && !j.error && typeof j.result !== "undefined") {
              self.currentPeerIdx = idx;
              self.setConnState("connected");
              return j.result;
            }
          }
        } catch (e) {}
      }
      self.setConnState("disconnected");
      return null;
    })();
    this.inFlight[key] = task;
    try { return await task; } finally { delete this.inFlight[key]; }
  },

  syncEquinoxNode: async function() {
    var st = await this.rpcCall("eqx_getNodeStatus", []);
    if (st && typeof st.best_height === "number") {
      S.height = st.best_height;
      S.finalized = st.finalized_height || 0;
    }
    if (S.addr && S.addr.indexOf("E") === 0) {
      var bal = await this.rpcCall("eqx_getBalance", [S.addr]);
      if (bal && typeof bal.spendable_atomic === "number") {
        var liveEqx = bal.spendable_atomic / 1e8;
        if (liveEqx > 0) S.eqx = liveEqx;
      }
      var utxos = await this.rpcCall("eqx_getAddressUtxos", [S.addr]);
      if (utxos && Array.isArray(utxos.utxos)) this.cachedUtxos = utxos.utxos;
    }
    if (typeof updateAllUI === "function") updateAllUI();
  },

  resolveDepositAddressForConfig: function(cfg, derivedAddresses) {
    if (!cfg || typeof EQX_QR === "undefined") return "";
    var drv = EQX_QR.resolveUnlockedDepositAddresses(derivedAddresses);
    if (!drv) return "";
    if (cfg.chainHex === "solana") return drv.SOLANA_SPL || "";
    if (cfg.chainHex === "btc") return drv.BTC_SEGWIT || "";
    if (cfg.prefix === "T" || cfg.chainHex === "tron") return drv.TRON_TRC20 || "";
    if (cfg.prefix === "E") return drv.EQX_NATIVE || "";
    if (cfg.chainHex === "ton") return drv.TON_MAINNET || "";
    if (cfg.prefix === "0x") return drv.EVM_SHARED || "";
    return "";
  },

  mountEquinoxCleanUI: function() {
    var fakeInp = document.getElementById("webhookTestAmtInput");
    if (fakeInp) {
      fakeInp.type = "text";
      fakeInp.value = "";
      fakeInp.id = "realDepositTxHashInput";
      fakeInp.style.width = "60%";
      fakeInp.style.fontFamily = "Consolas, monospace";
      fakeInp.placeholder = "Paste On-Chain TxHash (0x... / txid) to verify";
      var btn = fakeInp.nextElementSibling;
      if (btn) btn.textContent = "Verify On-Chain TxHash via RPC";
    }
    var recent = document.getElementById("binanceRecentDepositsBody");
    if (recent && recent.innerHTML.indexOf("50,000.00") !== -1) {
      recent.innerHTML = '<tr><td colspan="5" style="color:var(--text-gray);text-align:center;">Waiting for verified on-chain incoming transfers...</td></tr>';
    }
    var wdrBtn = document.getElementById("btnSingleWithdraw");
    if (wdrBtn) wdrBtn.textContent = "1. Review & Simulate Send (Equinox Pre-Sign Guard)";
  }
};

window.persistActiveWalletBalances = function() {
  if (typeof EQX_AUTH !== "undefined" && S.addr) {
    EQX_AUTH.updateWalletBalances(S.addr, S.eqx, S.usdt, S.btc, S.bnb, S.eth, S.sol);
  }
};

window.onDepositAssetChange = function() {
  var assetEl = document.getElementById("depAsset");
  var chainSel = document.getElementById("depChain");
  if (!assetEl || !chainSel) return;
  var list = CHAIN_MATRIX[assetEl.value] || CHAIN_MATRIX.USDT;
  chainSel.innerHTML = list.map(function(c, idx) {
    return '<option value="' + idx + '">' + c.name + '</option>';
  }).join("");
  window.onDepositChainChange();
};

window.onDepositChainChange = function() {
  var assetEl = document.getElementById("depAsset");
  var chainEl = document.getElementById("depChain");
  if (!assetEl || !chainEl) return;
  var asset = assetEl.value;
  var idx = parseInt(chainEl.value, 10) || 0;
  var list = CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT;
  var cfg = list[idx] || list[0];
  var derivedSource = (typeof S !== "undefined" && S.derivedAddresses) ? S.derivedAddresses : null;
  var activeAddr = EQX_WALLET_ENGINE.resolveDepositAddressForConfig(cfg, derivedSource);

  var titleEl = document.getElementById("depVaultTitle");
  var addrBox = document.getElementById("depAddressBox");
  var rpcLbl = document.getElementById("depRpcEndpointLabel");
  var minEl = document.getElementById("depMinAmtInfo");
  var confEl = document.getElementById("depConfInfo");
  var contractEl = document.getElementById("depMinNotice");
  var tabBtnDep = document.getElementById("tabBtnDep");

  if (!activeAddr) {
    cfg.depAddr = "";
    if (titleEl) {
      titleEl.textContent = "Deposit Unavailable (" + asset + " \u2014 " + cfg.id + "): Unlock Wallet to Derive Keys";
    }
    if (addrBox) {
      addrBox.value = "";
      addrBox.placeholder = "Wallet locked or external chain key not derived";
      addrBox.disabled = true;
    }
    if (tabBtnDep) tabBtnDep.disabled = true;
    if (rpcLbl) rpcLbl.textContent = "Locked / Key Not Derived";
    if (minEl) minEl.textContent = cfg.minDep || ("1.00 " + asset);
    if (confEl) confEl.textContent = (cfg.reqConf || 15) + " Block Confirmations";
    if (contractEl) contractEl.textContent = "External chain deposit disabled until wallet unlock";
    if (typeof EQX_QR !== "undefined" && typeof EQX_QR.clearCanvasQR === "function") {
      EQX_QR.clearCanvasQR("depQrCanvas");
    }
    return;
  }

  cfg.depAddr = activeAddr;
  if (addrBox) {
    addrBox.disabled = false;
    addrBox.placeholder = "";
    addrBox.value = activeAddr;
  }
  if (tabBtnDep) tabBtnDep.disabled = false;
  if (titleEl) titleEl.textContent = "Equinox Self-Custody Receive Address (" + asset + " \u2014 " + cfg.id + "):";
  if (rpcLbl) rpcLbl.textContent = cfg.id + " Watcher Ready";
  if (minEl) minEl.textContent = cfg.minDep || ("1.00 " + asset);
  if (confEl) confEl.textContent = (cfg.reqConf || 15) + " Block Confirmations";
  if (contractEl) {
    contractEl.textContent = cfg.usdtContract
      ? ("Token: ..." + cfg.usdtContract.substring(cfg.usdtContract.length - 8))
      : "Equinox Native HD Vault";
  }

  EQX_QR.renderCanvasQR("depQrCanvas", activeAddr);
  if (typeof EQX_EXCHANGE_GATEWAY !== "undefined") {
    EQX_EXCHANGE_GATEWAY.scanActiveDepositAddressOnChain();
  }
};

window.onWithdrawAssetChange = function() {
  var assetEl = document.getElementById("wdrAsset");
  var chainSel = document.getElementById("wdrChain");
  if (!assetEl || !chainSel) return;
  var list = CHAIN_MATRIX[assetEl.value] || CHAIN_MATRIX.USDT;
  chainSel.innerHTML = list.map(function(c, idx) {
    return '<option value="' + idx + '">' + c.name + '</option>';
  }).join("");
  window.onWithdrawChainChange();
};

window.onWithdrawChainChange = function() {
  var asset = document.getElementById("wdrAsset").value;
  var idx = parseInt(document.getElementById("wdrChain").value, 10) || 0;
  var list = CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT;
  var cfg = list[idx] || list[0];
  var avail = getAssetBalance(asset);

  document.getElementById("wdrAvailTag").textContent = "Avail: " + avail.toLocaleString(undefined, { maximumFractionDigits: 4 }) + " " + asset;
  document.getElementById("wdrFeeTag").textContent = "Network Fee: " + cfg.fee + " " + asset;
  document.getElementById("wdrAddrLabel").textContent = "3. Recipient " + asset + " Address (" + cfg.name + "):";
  document.getElementById("wdrDestAddr").value = cfg.verifiedRecipient || "";
  window.validateWithdrawAddressLive();
  window.updateWithdrawNetPreview();
};

window.generateFreshRecipientAddr = function() {
  var asset = document.getElementById("wdrAsset").value;
  var idx = parseInt(document.getElementById("wdrChain").value, 10) || 0;
  var cfg = (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[idx] || (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[0];
  document.getElementById("wdrDestAddr").value = cfg.verifiedRecipient || "";
  window.validateWithdrawAddressLive();
};

window.validateWithdrawAddressLive = function() {
  var asset = document.getElementById("wdrAsset").value;
  var idx = parseInt(document.getElementById("wdrChain").value, 10) || 0;
  var cfg = (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[idx] || (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[0];
  var addr = document.getElementById("wdrDestAddr").value.trim();
  var msgEl = document.getElementById("wdrAddrValidationMsg");
  EQX_WALLET_ENGINE.pendingPlan = null;

  var verdict = EQX_QR.verifyChainAddressStrict(cfg, addr);
  msgEl.style.color = verdict.valid ? "var(--success)" : "var(--error)";
  msgEl.textContent = (verdict.valid ? "\u2713 " : "\u2717 ") + verdict.reason;
  return verdict.valid;
};

window.updateWithdrawNetPreview = function() {
  var asset = document.getElementById("wdrAsset").value;
  var idx = parseInt(document.getElementById("wdrChain").value, 10) || 0;
  var cfg = (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[idx] || (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[0];
  var amt = parseFloat(document.getElementById("wdrAmountInput").value) || 0;
  var net = Math.max(0, amt - cfg.fee);
  var dec = (asset === "BTC" || asset === "ETH" || asset === "BNB" || asset === "SOL") ? 5 : 2;
  document.getElementById("wdrNetReceive").textContent = "Net Receive: " + net.toFixed(dec) + " " + asset;
  EQX_WALLET_ENGINE.pendingPlan = null;
};

window.fillWithdrawPct = function(pct) {
  var asset = document.getElementById("wdrAsset").value;
  var avail = getAssetBalance(asset);
  var dec = (asset === "BTC" || asset === "ETH" || asset === "BNB" || asset === "SOL") ? 5 : 2;
  document.getElementById("wdrAmountInput").value = (avail * pct).toFixed(dec);
  window.updateWithdrawNetPreview();
};

// STEP 1 (confirmed: false): Trust Wallet TransactionPlan + Phantom Pre-Sign Simulation
window.processSingleClickWithdrawal = function() {
  var asset = document.getElementById("wdrAsset").value;
  var idx = parseInt(document.getElementById("wdrChain").value, 10) || 0;
  var cfg = (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[idx] || (CHAIN_MATRIX[asset] || CHAIN_MATRIX.USDT)[0];
  var dest = document.getElementById("wdrDestAddr").value.trim();
  var amt = parseFloat(document.getElementById("wdrAmountInput").value) || 0;
  var avail = getAssetBalance(asset);

  var box = document.getElementById("wdrGatewayLiveBox");
  var title = document.getElementById("wdrStageTitle");
  var pct = document.getElementById("wdrStagePct");
  var bar = document.getElementById("wdrProgressBar");
  var details = document.getElementById("wdrStageDetails");
  box.style.display = "block";

  var check = EQX_QR.verifyChainAddressStrict(cfg, dest);
  if (!check.valid) {
    title.style.color = "var(--error)";
    title.textContent = "Send Blocked: Invalid Address Checksum!";
    pct.textContent = "INVALID_ADDRESS";
    bar.style.width = "0%";
    details.textContent = check.reason;
    showToast("Blocked: Invalid Recipient Address!");
    return;
  }

  if (amt <= cfg.fee || amt > avail) {
    title.style.color = "var(--error)";
    title.textContent = "Insufficient Spendable Balance!";
    pct.textContent = "INSUFFICIENT_FUNDS";
    bar.style.width = "0%";
    details.textContent = "Required: " + amt + " " + asset + " | Available: " + avail.toFixed(5) + " " + asset;
    showToast("Insufficient " + asset + " Balance!");
    return;
  }

  var netReceive = amt - cfg.fee;
  var changeAfter = avail - amt;
  var preImageStr = "EQX_PLAN|" + cfg.id + "|" + S.addr + "|" + dest + "|" + amt + "|" + cfg.fee + "|" + S.height;
  var preImageHash = "0x" + EQX_QR.bytesToHex(EQX_QR.sha256dBytes(preImageStr));

  EQX_WALLET_ENGINE.pendingPlan = {
    asset: asset, cfg: cfg, dest: dest, gross: amt, fee: cfg.fee,
    net: netReceive, change: changeAfter, preImageHash: preImageHash
  };

  title.style.color = "var(--gold)";
  title.textContent = "PREVIEW ONLY - NOT SIGNED OR SENT";
  pct.textContent = "NOT_SENT";
  bar.style.width = "0%";
  details.innerHTML =
    '<div style="background:#0c1422;border:1px solid var(--gold);border-radius:8px;padding:10px;margin-top:4px;">' +
      '<div>\u2022 <b>Sender Balance Change (MINUS):</b> <span style="color:var(--error)">-' + amt.toFixed(5) + ' ' + asset + '</span></div>' +
      '<div>\u2022 <b>Recipient Net Arrival (PLUS):</b> <span style="color:var(--success)">+' + netReceive.toFixed(5) + ' ' + asset + '</span> &rarr; ' + dest + '</div>' +
      '<div>\u2022 <b>Remaining Change Output:</b> ' + changeAfter.toFixed(5) + ' ' + asset + '</div>' +
      '<div style="color:var(--error);margin-top:8px;">Preview only. Transaction signing and broadcast are unavailable; no transaction will be sent.</div>' +
      '<button type="button" class="del-btn" style="margin-top:8px;" onclick="cancelEquinoxWithdrawalPlan()">Close preview</button>' +
    '</div>';
  showToast("Preview only; no transaction was sent.");
};

window.confirmAndSignEquinoxWithdrawal = function() {
  EQX_WALLET_ENGINE.pendingPlan = null;
  var title = document.getElementById("wdrStageTitle");
  var pct = document.getElementById("wdrStagePct");
  var bar = document.getElementById("wdrProgressBar");
  var details = document.getElementById("wdrStageDetails");
  title.style.color = "var(--error)";
  title.textContent = "Transaction unavailable";
  pct.textContent = "NOT_SENT";
  bar.style.width = "0%";
  details.textContent = "This desktop client cannot sign or broadcast transactions. No transaction was sent and no balance was changed.";
  showToast("Transaction unavailable; no transaction was sent.");
};

window.cancelEquinoxWithdrawalPlan = function() {
  EQX_WALLET_ENGINE.pendingPlan = null;
  document.getElementById("wdrGatewayLiveBox").style.display = "none";
};

window.addEventListener("DOMContentLoaded", function() {
  EQX_WALLET_ENGINE.mountEquinoxCleanUI();
  window.onDepositAssetChange();
  window.onWithdrawAssetChange();
  EQX_WALLET_ENGINE.syncEquinoxNode();
  setInterval(function() { EQX_WALLET_ENGINE.syncEquinoxNode(); }, 6000);
});
EQX_WALLET_ENGINE.mountEquinoxCleanUI();

