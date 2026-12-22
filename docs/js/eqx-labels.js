// Read-Only GitOps Public Address Labels Helper for EquinoxScan Explorer
// Fetches /api/v1/labels (with static config/labels.json fallback) and fails gracefully.
(function (root) {
  "use strict";

  var VALID_CATEGORIES = {
    faucet: { title: "Faucet", cssClass: "eqx-lbl-faucet" },
    vault: { title: "Vault", cssClass: "eqx-lbl-vault" },
    timelock: { title: "Timelock", cssClass: "eqx-lbl-timelock" },
    liquidity: { title: "Liquidity", cssClass: "eqx-lbl-liquidity" },
    burn_disabled: { title: "Burn Disabled", cssClass: "eqx-lbl-burn" },
    ecosystem: { title: "Ecosystem", cssClass: "eqx-lbl-ecosystem" }
  };

  function escapeHtml(str) {
    return String(str === null || str === undefined ? "" : str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function createLabelsStore() {
    var byAddress = Object.create(null);
    var entries = [];
    var meta = { loaded: false, source: null, schema_version: null, updated_at: null };

    function ingestDocument(doc, source) {
      if (!doc || typeof doc !== "object" || !Array.isArray(doc.labels)) {
        return false;
      }
      var nextMap = Object.create(null);
      var nextList = [];
      for (var i = 0; i < doc.labels.length; i++) {
        var item = doc.labels[i];
        if (!item || typeof item !== "object") continue;
        var addr = typeof item.address === "string" ? item.address.trim() : "";
        var label = typeof item.label === "string" ? item.label.trim() : "";
        var category = typeof item.category === "string" ? item.category.trim() : "";
        if (!addr || !label || !VALID_CATEGORIES[category]) continue;
        var normalized = {
          address: addr,
          label: label,
          category: category,
          network: item.network === "mainnet" ? "mainnet" : (item.network === "testnet" ? "testnet" : ""),
          verified: Boolean(item.verified),
          description: typeof item.description === "string" ? item.description.trim() : ""
        };
        if (!nextMap[addr]) {
          nextMap[addr] = normalized;
          nextList.push(normalized);
        }
      }
      byAddress = nextMap;
      entries = nextList;
      meta = {
        loaded: true,
        source: source || "unknown",
        schema_version: doc.schema_version || 1,
        updated_at: doc.updated_at || null
      };
      return true;
    }

    function lookup(address, preferredNetwork) {
      if (typeof address !== "string") return null;
      var trimmed = address.trim();
      if (!trimmed) return null;
      var entry = byAddress[trimmed] || null;
      if (!entry) return null;
      if (preferredNetwork && entry.network && entry.network !== preferredNetwork) {
        return entry;
      }
      return entry;
    }

    function renderBadgeHtml(address, preferredNetwork) {
      var entry = lookup(address, preferredNetwork);
      if (!entry) return "";
      var catMeta = VALID_CATEGORIES[entry.category] || { title: entry.category, cssClass: "eqx-lbl-default" };
      var icon = entry.verified ? "&#10003;" : "&#8505;";
      var netMismatch = preferredNetwork && entry.network && entry.network !== preferredNetwork;
      var netSuffix = netMismatch ? " (" + escapeHtml(entry.network) + ")" : "";
      var tooltipParts = [entry.label, catMeta.title];
      if (entry.network) tooltipParts.push(entry.network);
      if (entry.description) tooltipParts.push(entry.description);
      var tooltip = escapeHtml(tooltipParts.join(" — "));
      var verifiedClass = entry.verified ? "eqx-lbl-verified" : "eqx-lbl-unverified";
      return (
        '<span class="eqx-label-badge ' + catMeta.cssClass + " " + verifiedClass + '" title="' + tooltip + '">' +
        '<span class="eqx-label-icon">' + icon + "</span>" +
        '<span class="eqx-label-text">' + escapeHtml(entry.label) + netSuffix + "</span>" +
        "</span>"
      );
    }

    function renderAddressHtml(address, preferredNetwork) {
      var safeAddr = escapeHtml(address || "");
      var badge = renderBadgeHtml(address, preferredNetwork);
      if (!badge) return '<span class="eqx-addr-mono">' + safeAddr + "</span>";
      return '<span class="eqx-addr-wrap"><span class="eqx-addr-mono">' + safeAddr + "</span> " + badge + "</span>";
    }

    function getCandidateUrls(network) {
      var urls = [];
      var q = network ? "?network=" + encodeURIComponent(network) : "";
      try {
        var customGw = "";
        if (typeof root !== "undefined") {
          if (typeof root.EQX_GATEWAY_URL === "string") customGw = root.EQX_GATEWAY_URL.trim();
          else if (root.localStorage) customGw = (root.localStorage.getItem("eqx_gateway_url") || "").trim();
        }
        if (customGw) {
          urls.push(customGw.replace(/\/+$/, "") + "/api/v1/labels" + q);
        }
      } catch (_) {}

      try {
        if (typeof root !== "undefined" && root.location && (root.location.protocol === "http:" || root.location.protocol === "https:")) {
          urls.push("/api/v1/labels" + q);
          urls.push("config/labels.json");
          urls.push("../config/labels.json");
          urls.push("../../../../config/labels.json");
        }
      } catch (_) {}

      urls.push("http://127.0.0.1:8080/api/v1/labels" + q);
      urls.push("http://127.0.0.1:18787/api/v1/labels" + q);
      return urls;
    }

    async function load(options) {
      var opts = options || {};
      var fetchFn = opts.fetchFn || (typeof fetch === "function" ? fetch : null);
      if (!fetchFn) return { loaded: false, entries: [] };

      var candidates = opts.urls || getCandidateUrls(opts.network || null);
      var timeoutMs = typeof opts.timeoutMs === "number" ? opts.timeoutMs : 2000;

      for (var i = 0; i < candidates.length; i++) {
        var url = candidates[i];
        try {
          var ctrl = typeof AbortController === "function" ? new AbortController() : null;
          var timer = ctrl ? setTimeout(function () { ctrl.abort(); }, timeoutMs) : null;
          var res = await fetchFn(url, {
            method: "GET",
            headers: { Accept: "application/json" },
            signal: ctrl ? ctrl.signal : undefined
          });
          if (timer) clearTimeout(timer);
          if (res && res.ok) {
            var json = await res.json();
            if (ingestDocument(json, url)) {
              return { loaded: true, source: url, entries: entries.slice() };
            }
          }
        } catch (_) {
          // Graceful fallback: silently try next source or continue without labels
        }
      }
      return { loaded: meta.loaded, source: meta.source, entries: entries.slice() };
    }

    return {
      ingestDocument: ingestDocument,
      lookup: lookup,
      renderBadgeHtml: renderBadgeHtml,
      renderAddressHtml: renderAddressHtml,
      load: load,
      getEntries: function (network) {
        if (!network) return entries.slice();
        return entries.filter(function (e) { return !e.network || e.network === network; });
      },
      getMeta: function () { return Object.assign({}, meta); }
    };
  }

  var api = createLabelsStore();
  api.createStore = createLabelsStore;
  api.escapeHtml = escapeHtml;

  if (typeof root !== "undefined") {
    root.EQX_LABELS = api;
  }
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  }
})(typeof window !== "undefined" ? window : globalThis);
