// Central Mainnet / Testnet Network Switcher & Address Prefix Guard for Equinox Desktop
(function () {
  "use strict";

  var STORAGE_NET_KEY = "eqx_desktop_active_network_v1";
  var STORAGE_RPC_PREFIX = "eqx_desktop_custom_rpc_v1_";

  var CONFIGS = {
    mainnet: {
      id: "mainnet",
      name: "Equinox Mainnet",
      symbol: "EQX",
      chainId: 9333,
      chainHex: "0x2475",
      defaultRpcUrl: "http://127.0.0.1:9333",
      p2pPort: 9332,
      addressPrefix: "eqx",
      faucetEnabled: false
    },
    testnet: {
      id: "testnet",
      name: "Equinox Testnet",
      symbol: "tEQX",
      chainId: 9333,
      chainHex: "0x2475",
      defaultRpcUrl: "http://127.0.0.1:19333",
      p2pPort: 19332,
      addressPrefix: "teqx",
      faucetEnabled: true
    }
  };

  function readStorage(key) {
    try {
      return window.localStorage ? window.localStorage.getItem(key) : null;
    } catch (_) {
      return null;
    }
  }

  function writeStorage(key, value) {
    try {
      if (!window.localStorage) return;
      if (value === null || value === undefined || value === "") {
        window.localStorage.removeItem(key);
      } else {
        window.localStorage.setItem(key, String(value));
      }
    } catch (_) {}
  }

  var initialNet = readStorage(STORAGE_NET_KEY);
  if (initialNet !== "mainnet" && initialNet !== "testnet") {
    initialNet = "testnet";
  }

  var listeners = [];

  var api = {
    activeNetwork: initialNet,
    getConfig: function (netId) {
      var id = netId === "mainnet" ? "mainnet" : (netId === "testnet" ? "testnet" : this.activeNetwork);
      var base = CONFIGS[id];
      var customRpc = (readStorage(STORAGE_RPC_PREFIX + id) || "").trim();
      return {
        id: base.id,
        name: base.name,
        symbol: base.symbol,
        chainId: base.chainId,
        chainHex: base.chainHex,
        defaultRpcUrl: base.defaultRpcUrl,
        rpcUrl: customRpc || base.defaultRpcUrl,
        p2pPort: base.p2pPort,
        addressPrefix: base.addressPrefix,
        faucetEnabled: base.id === "mainnet" ? false : base.faucetEnabled
      };
    },
    get rpcUrl() {
      return this.getConfig().rpcUrl;
    },
    get chainId() {
      return this.getConfig().chainId;
    },
    get chainHex() {
      return this.getConfig().chainHex;
    },
    get symbol() {
      return this.getConfig().symbol;
    },
    get addressPrefix() {
      return this.getConfig().addressPrefix;
    },
    get faucetEnabled() {
      return this.getConfig().faucetEnabled;
    },
    isMainnet: function () {
      return this.activeNetwork === "mainnet";
    },
    isTestnet: function () {
      return this.activeNetwork === "testnet";
    },
    switchNetwork: function (netId) {
      var target = netId === "mainnet" ? "mainnet" : "testnet";
      this.activeNetwork = target;
      writeStorage(STORAGE_NET_KEY, target);
      var cfg = this.getConfig();
      for (var i = 0; i < listeners.length; i++) {
        try {
          listeners[i](cfg);
        } catch (err) {
          console.warn("[EQX_NETWORK] Listener error:", err);
        }
      }
      return cfg;
    },
    setCustomRpcUrl: function (netId, url) {
      var target = netId === "mainnet" ? "mainnet" : "testnet";
      var trimmed = (url || "").trim();
      var base = CONFIGS[target];
      if (!trimmed || trimmed === base.defaultRpcUrl) {
        writeStorage(STORAGE_RPC_PREFIX + target, null);
      } else {
        writeStorage(STORAGE_RPC_PREFIX + target, trimmed);
      }
      var cfg = this.getConfig();
      if (target === this.activeNetwork) {
        for (var i = 0; i < listeners.length; i++) {
          try {
            listeners[i](cfg);
          } catch (_) {}
        }
      }
      return cfg;
    },
    validateRecipientAddress: function (address) {
      var cfg = this.getConfig();
      var trimmed = (address || "").trim();
      if (!trimmed) {
        return { valid: false, reason: "Recipient address is required." };
      }
      var lower = trimmed.toLowerCase();
      if (cfg.id === "mainnet") {
        if (lower.indexOf("teqx") === 0) {
          return {
            valid: false,
            reason: "Rejected Testnet address (teqx...) on Equinox Mainnet."
          };
        }
        if (lower.indexOf("eqx") !== 0 && trimmed.charAt(0) !== "E") {
          return {
            valid: false,
            reason: "Invalid Equinox Mainnet address: expected prefix 'eqx' or 'E'."
          };
        }
      } else {
        if (lower.indexOf("eqx") === 0) {
          return {
            valid: false,
            reason: "Rejected Mainnet address (eqx...) on Equinox Testnet."
          };
        }
        if (lower.indexOf("teqx") !== 0 && trimmed.charAt(0) !== "E") {
          return {
            valid: false,
            reason: "Invalid Equinox Testnet address: expected prefix 'teqx' or 'E'."
          };
        }
      }
      if (trimmed.length < 10) {
        return { valid: false, reason: "Equinox address is too short." };
      }
      return {
        valid: true,
        reason: "Verified " + cfg.name + " (" + cfg.addressPrefix + "...) address."
      };
    },
    onChange: function (fn) {
      if (typeof fn === "function" && listeners.indexOf(fn) === -1) {
        listeners.push(fn);
      }
    }
  };

  window.EQX_NETWORK = api;
})();
