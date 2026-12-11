var EQX_AUTH = {
  failedAttempts: 0,
  maxAttempts: 10,
  backoffUntilMs: 0,
  storageKey: "EQX_ENCRYPTED_VAULT_V11",
  currentChallengeIndex: 0,
  currentGeneratedSeed: "",

  loadWallets: function() {
    var raw = localStorage.getItem(this.storageKey);
    if (!raw) return [];
    var wallets;
    try {
      wallets = JSON.parse(raw);
    } catch (error) {
      throw new Error("Stored wallet data is invalid JSON.");
    }
    if (!Array.isArray(wallets)) throw new Error("Stored wallet data is invalid.");
    wallets.forEach(function(wallet) {
      if (
        !wallet ||
        typeof wallet.label !== "string" ||
        !/^0x[0-9a-f]{40}$/i.test(wallet.address || "") ||
        !wallet.vault ||
        typeof wallet.vault !== "object"
      ) {
        throw new Error("Stored wallet profile is invalid.");
      }
    });
    return wallets;
  },

  saveWallets: function(wallets) {
    localStorage.setItem(this.storageKey, JSON.stringify(wallets));
  },

  updateWalletBalances: function(addr, eqx, usdt, btc, bnb, eth, sol, ton) {
    var wallets = this.loadWallets();
    var wallet = wallets.find(function(item) { return item.address === addr; });
    if (!wallet) return;
    wallet.balances = {
      eqx: Number(eqx) || 0,
      usdt: Number(usdt) || 0,
      btc: Number(btc) || 0,
      bnb: Number(bnb) || 0,
      eth: Number(eth) || 0,
      sol: Number(sol) || 0,
      ton: Number(ton) || 0
    };
    this.saveWallets(wallets);
  },

  generateFreshSeedAndChallenge: function() {
    if (!window.crypto || !window.crypto.getRandomValues) {
      throw new Error("A cryptographically secure random number generator is required.");
    }
    var phrase = EQX_WALLET_CRYPTO.generateMnemonic();
    var words = phrase.split(" ");
    var randomIndex = new Uint32Array(1);
    window.crypto.getRandomValues(randomIndex);
    this.currentGeneratedSeed = phrase;
    this.currentChallengeIndex = randomIndex[0] % words.length;
    return {
      seed: phrase,
      challengeWordNum: this.currentChallengeIndex + 1,
      expectedWord: words[this.currentChallengeIndex]
    };
  },

  deriveAddressFromSeed: function(seedText) {
    return EQX_WALLET_CRYPTO.deriveEvmAddress(seedText);
  },

  deriveMultiChainAddressesFromSeed: function(seedText) {
    if (typeof EQX_WALLET_CRYPTO.deriveMultiChainAddresses === "function") {
      return EQX_WALLET_CRYPTO.deriveMultiChainAddresses(seedText);
    }
    return null;
  },

  decryptSeedWithPassword: function(vault, password) {
    return EQX_WALLET_CRYPTO.decryptMnemonic(vault, password);
  },

  verifyLogin: async function(selectedAddr, password) {
    var now = Date.now();
    if (now < this.backoffUntilMs) {
      var waitSec = Math.ceil((this.backoffUntilMs - now) / 1000);
      return { ok: false, msg: "Security backoff active. Try again in " + waitSec + "s." };
    }
    if (this.failedAttempts >= this.maxAttempts) {
      return { ok: false, msg: "Account temporarily locked after repeated failed attempts." };
    }

    var wallet = this.loadWallets().find(function(item) { return item.address === selectedAddr; });
    if (!wallet) return { ok: false, msg: "Wallet profile not found." };
    try {
      var phrase = await this.decryptSeedWithPassword(wallet.vault, password);
      if (this.deriveAddressFromSeed(phrase).toLowerCase() !== wallet.address.toLowerCase()) {
        throw new Error("Encrypted wallet vault is invalid.");
      }
      var derivedAddresses = this.deriveMultiChainAddressesFromSeed(phrase);
      this.failedAttempts = 0;
      this.backoffUntilMs = 0;
      return { ok: true, wallet: this.toSessionWallet(wallet, derivedAddresses), msg: "Unlocked " + wallet.label };
    } catch (error) {
      if (error && error.message === "Incorrect password") {
        this.failedAttempts++;
        this.backoffUntilMs = now + Math.pow(2, Math.min(this.failedAttempts, 6)) * 1000;
        return { ok: false, msg: "Incorrect password" };
      }
      throw error;
    }
  },

  registerAccount: async function(label, password, challengeAnswer) {
    var cleanLabel = String(label || "").trim();
    if (cleanLabel.length < 3) return { ok: false, msg: "Wallet label must be at least 3 characters." };
    if (String(password || "").length < 8) {
      return { ok: false, msg: "Password must be at least 8 characters." };
    }
    if (!EQX_WALLET_CRYPTO.validateMnemonic(this.currentGeneratedSeed)) {
      return { ok: false, msg: "Generate a valid BIP-39 recovery phrase before creating the wallet." };
    }
    var words = this.currentGeneratedSeed.split(" ");
    if (String(challengeAnswer || "").trim().toLowerCase() !== words[this.currentChallengeIndex]) {
      return {
        ok: false,
        msg: "Recovery phrase challenge failed: word #" + (this.currentChallengeIndex + 1) + " does not match."
      };
    }

    var address = this.deriveAddressFromSeed(this.currentGeneratedSeed);
    var derivedAddresses = this.deriveMultiChainAddressesFromSeed(this.currentGeneratedSeed);
    var wallets = this.loadWallets();
    if (wallets.some(function(wallet) { return wallet.address.toLowerCase() === address.toLowerCase(); })) {
      return { ok: false, msg: "This wallet already exists in the account list." };
    }
    var wallet = {
      label: cleanLabel,
      address: address,
      vault: await EQX_WALLET_CRYPTO.encryptMnemonic(this.currentGeneratedSeed, password),
      balances: { eqx: 0, usdt: 0, btc: 0, bnb: 0, eth: 0, sol: 0, ton: 0 }
    };
    wallets.push(wallet);
    this.saveWallets(wallets);
    this.currentGeneratedSeed = "";
    return { ok: true, wallet: this.toSessionWallet(wallet, derivedAddresses), msg: "Created encrypted wallet: " + cleanLabel };
  },

  recoverAccount: async function(seedPhraseInput, password) {
    var phrase = EQX_WALLET_CRYPTO.normalizeMnemonic(seedPhraseInput);
    if (!EQX_WALLET_CRYPTO.validateMnemonic(phrase)) {
      return { ok: false, msg: "Invalid 12-word BIP-39 recovery phrase" };
    }
    if (String(password || "").length < 8) {
      return { ok: false, msg: "Password must be at least 8 characters." };
    }
    var address = this.deriveAddressFromSeed(phrase);
    var derivedAddresses = this.deriveMultiChainAddressesFromSeed(phrase);
    var wallets = this.loadWallets();
    var existing = wallets.find(function(wallet) {
      return wallet.address.toLowerCase() === address.toLowerCase();
    });
    var wallet = existing || {
      label: "Recovered Wallet (" + address.substring(0, 8) + ")",
      address: address,
      balances: { eqx: 0, usdt: 0, btc: 0, bnb: 0, eth: 0, sol: 0, ton: 0 }
    };
    wallet.vault = await EQX_WALLET_CRYPTO.encryptMnemonic(phrase, password);
    if (!existing) wallets.push(wallet);
    this.saveWallets(wallets);
    this.failedAttempts = 0;
    this.backoffUntilMs = 0;
    return { ok: true, wallet: this.toSessionWallet(wallet, derivedAddresses), msg: "Recovered wallet: " + wallet.label };
  },

  toSessionWallet: function(wallet, derivedAddresses) {
    var balances = wallet.balances || {};
    return {
      label: wallet.label,
      address: wallet.address,
      derivedAddresses: derivedAddresses || null,
      eqx: Number(balances.eqx) || 0,
      usdt: Number(balances.usdt) || 0,
      btc: Number(balances.btc) || 0,
      bnb: Number(balances.bnb) || 0,
      eth: Number(balances.eth) || 0,
      sol: Number(balances.sol) || 0,
      ton: Number(balances.ton) || 0
    };
  }
};
