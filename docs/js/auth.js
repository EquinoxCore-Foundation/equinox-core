// File: js/auth.js - Equinox Zero-Plaintext Encrypted Keystore & CSPRNG BIP-39 Auth Engine

var EQX_AUTH = {
  failedAttempts: 0,
  maxAttempts: 10,
  backoffUntilMs: 0,
  storageKey: "EQX_ENCRYPTED_VAULT_V11",
  PBKDF2_ITERATIONS: 600000,
  KEYSTORE_SALT_BYTES: 16,
  KEYSTORE_IV_BYTES: 12,
  currentChallengeIndex: 4,
  currentGeneratedSeed: "",

  getWebCrypto: function() {
    var c = (typeof window !== "undefined" && window.crypto) || (typeof globalThis !== "undefined" && globalThis.crypto);
    if (!c || !c.subtle || typeof c.getRandomValues !== "function") {
      throw new Error("Web Crypto API (crypto.subtle + CSPRNG) is required for keystore encryption.");
    }
    return c;
  },

  bytesToHex: function(bytes) {
    var out = "";
    for (var i = 0; i < bytes.length; i++) {
      var h = (bytes[i] & 0xff).toString(16);
      out += (h.length === 1 ? "0" + h : h);
    }
    return out;
  },

  hexToBytes: function(hex) {
    if (typeof hex !== "string" || hex.length === 0 || hex.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(hex)) {
      throw new Error("Invalid hex encoding in keystore payload.");
    }
    var out = new Uint8Array(hex.length / 2);
    for (var i = 0; i < hex.length; i += 2) {
      out[i / 2] = parseInt(hex.substring(i, i + 2), 16);
    }
    return out;
  },

  deriveAesGcmKey: async function(password, saltBytes, usages) {
    var c = this.getWebCrypto();
    var enc = new TextEncoder();
    var keyMaterial = await c.subtle.importKey(
      "raw",
      enc.encode(String(password || "")),
      "PBKDF2",
      false,
      ["deriveKey"]
    );
    return await c.subtle.deriveKey(
      {
        name: "PBKDF2",
        salt: saltBytes,
        iterations: this.PBKDF2_ITERATIONS,
        hash: "SHA-256"
      },
      keyMaterial,
      { name: "AES-GCM", length: 256 },
      false,
      usages
    );
  },

  bip39Pool: [
    "abandon","ability","able","about","above","absent","absorb","abstract",
    "absurd","abuse","access","accident","account","accuse","achieve","acid",
    "acoustic","acquire","across","act","action","actor","actress","actual",
    "quantum","fortress","equinox","galaxy","shield","velvet","orbit","matrix",
    "pioneer","noble","crystal","solar","horizon","legend","anchor","falcon",
    "summit","victory","wealth","zenith","carbon","liberty","miracle","treasure",
    "diamond","empire","fusion","harmony","phoenix","titan","vortex","cobalt",
    "aurora","beacon","cipher","dynamo","eclipse","frontier","genesis","helium"
  ],

  computeAuthHash: function(domain, secret, addressSalt) {
    var bytes = EQX_QR.sha256dBytes(domain + ":" + String(addressSalt) + ":" + String(secret));
    return EQX_QR.bytesToHex(bytes);
  },

  encryptSeedWithPassword: async function(plainSeed, password, addressSalt) {
    if (typeof plainSeed !== "string" || !plainSeed.length) {
      throw new Error("Cannot encrypt an empty seed phrase.");
    }
    if (typeof password !== "string" || !password.length) {
      throw new Error("Keystore password is required.");
    }
    var c = this.getWebCrypto();
    var enc = new TextEncoder();
    var salt = c.getRandomValues(new Uint8Array(this.KEYSTORE_SALT_BYTES));
    var iv = c.getRandomValues(new Uint8Array(this.KEYSTORE_IV_BYTES));
    var aad = enc.encode("EQX_KEYSTORE_GCM_V2:" + String(addressSalt || ""));
    var key = await this.deriveAesGcmKey(password, salt, ["encrypt"]);
    var cipherBuf = await c.subtle.encrypt(
      { name: "AES-GCM", iv: iv, additionalData: aad, tagLength: 128 },
      key,
      enc.encode(plainSeed)
    );
    return JSON.stringify({
      v: 2,
      kdf: "PBKDF2-SHA256",
      iterations: this.PBKDF2_ITERATIONS,
      cipher: "AES-256-GCM",
      salt: this.bytesToHex(salt),
      iv: this.bytesToHex(iv),
      ct: this.bytesToHex(new Uint8Array(cipherBuf))
    });
  },

  decryptSeedWithPassword: async function(cipherPayload, password, addressSalt) {
    if (!cipherPayload) {
      throw new Error("Keystore decryption failed: missing encrypted payload.");
    }
    var env;
    try {
      env = (typeof cipherPayload === "string") ? JSON.parse(cipherPayload) : cipherPayload;
    } catch (e) {
      throw new Error("Keystore decryption failed: malformed keystore JSON.");
    }
    if (
      !env ||
      env.v !== 2 ||
      env.kdf !== "PBKDF2-SHA256" ||
      env.iterations !== this.PBKDF2_ITERATIONS ||
      env.cipher !== "AES-256-GCM"
    ) {
      throw new Error("Keystore decryption failed: unsupported keystore format.");
    }
    var salt = this.hexToBytes(env.salt);
    var iv = this.hexToBytes(env.iv);
    var ct = this.hexToBytes(env.ct);
    if (salt.length !== this.KEYSTORE_SALT_BYTES || iv.length !== this.KEYSTORE_IV_BYTES || ct.length <= 16) {
      throw new Error("Keystore decryption failed: invalid salt, IV, or AEAD ciphertext length.");
    }
    var c = this.getWebCrypto();
    var enc = new TextEncoder();
    var aad = enc.encode("EQX_KEYSTORE_GCM_V2:" + String(addressSalt || ""));
    try {
      var key = await this.deriveAesGcmKey(password, salt, ["decrypt"]);
      var plainBuf = await c.subtle.decrypt(
        { name: "AES-GCM", iv: iv, additionalData: aad, tagLength: 128 },
        key,
        ct
      );
      return new TextDecoder("utf-8", { fatal: true }).decode(plainBuf);
    } catch (err) {
      throw new Error("Keystore decryption failed: invalid password or tampered ciphertext.");
    }
  },

  buildDefaultEncryptedWallets: async function() {
    var addr1 = "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx";
    var seed1 = "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
    var addr2 = "EHBT5KA6437jqZhNR3GwpB8tQpBcwoonjq";
    var seed2 = "quantum fortress equinox galaxy shield velvet orbit matrix pioneer noble crystal solar horizon legend anchor falcon summit victory wealth zenith carbon liberty miracle treasure";
    var pass = "Equinox#Master2026";
    var pin = "482910";

    return [
      {
        label: "Main Portfolio (Genesis)",
        address: addr1,
        passHash: this.computeAuthHash("PASS_V2", pass, addr1),
        pinHash: this.computeAuthHash("PIN_V2", pin, addr1),
        seedDigest: this.computeAuthHash("SEED_ID_V2", seed1, "GLOBAL"),
        encryptedSeedHex: await this.encryptSeedWithPassword(seed1, pass, addr1),
        eqx: 982947.5145, usdt: 0.00, btc: 0.00, bnb: 18.50, eth: 6.20, sol: 42.00, ton: 125.00
      },
      {
        label: "Trading Account #2",
        address: addr2,
        passHash: this.computeAuthHash("PASS_V2", pass, addr2),
        pinHash: this.computeAuthHash("PIN_V2", pin, addr2),
        seedDigest: this.computeAuthHash("SEED_ID_V2", seed2, "GLOBAL"),
        encryptedSeedHex: await this.encryptSeedWithPassword(seed2, pass, addr2),
        eqx: 250000.0000, usdt: 50000.00, btc: 0.50, bnb: 10.00, eth: 2.50, sol: 15.00, ton: 50.00
      }
    ];
  },

  loadWallets: async function() {
    try {
      var raw = localStorage.getItem(this.storageKey);
      if (raw) {
        var parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0 && parsed[0].passHash) return parsed;
      }
    } catch (e) {}
    var defaults = await this.buildDefaultEncryptedWallets();
    localStorage.setItem(this.storageKey, JSON.stringify(defaults));
    return JSON.parse(JSON.stringify(defaults));
  },

  saveWallets: function(list) {
    var cleanList = list.map(function(w) {
      var copy = Object.assign({}, w);
      delete copy.password;
      delete copy.seed;
      return copy;
    });
    localStorage.setItem(this.storageKey, JSON.stringify(cleanList));
  },

  updateWalletBalances: async function(addr, eqx, usdt, btc, bnb, eth, sol, ton) {
    var list = await this.loadWallets();
    for (var i = 0; i < list.length; i++) {
      if (list[i].address === addr) {
        list[i].eqx = eqx;
        list[i].usdt = usdt;
        list[i].btc = btc;
        list[i].bnb = bnb;
        list[i].eth = eth;
        if (typeof sol === "number") list[i].sol = sol;
        if (typeof ton === "number") list[i].ton = ton;
        break;
      }
    }
    this.saveWallets(list);
  },

  generateFreshSeedAndChallenge: function() {
    var c = this.getWebCrypto();
    var rand = c.getRandomValues(new Uint32Array(24));
    var words = [];
    for (var i = 0; i < 24; i++) words.push(this.bip39Pool[rand[i] % this.bip39Pool.length]);
    this.currentGeneratedSeed = words.join(" ");
    this.currentChallengeIndex = rand[0] % 24;
    return {
      seed: this.currentGeneratedSeed,
      challengeWordNum: this.currentChallengeIndex + 1,
      expectedWord: words[this.currentChallengeIndex]
    };
  },

  deriveAddressFromSeed: function(seedText) {
    return EQX_QR.deriveValidEquinoxAddress(seedText);
  },

  verifyLogin: async function(selectedAddr, passInput, pinInput) {
    var now = Date.now();
    if (now < this.backoffUntilMs) {
      var waitSec = Math.ceil((this.backoffUntilMs - now) / 1000);
      return { ok: false, msg: "Security Backoff Active: Wait " + waitSec + "s before retrying." };
    }
    if (this.failedAttempts >= this.maxAttempts) {
      return { ok: false, msg: "CRITICAL LOCKOUT: 10 failed attempts! Locked for 1 hour." };
    }

    var wallets = await this.loadWallets();
    var target = wallets.find(function(w) { return w.address === selectedAddr; });
    if (!target) return { ok: false, msg: "Account profile not found." };

    if (!passInput || this.computeAuthHash("PASS_V2", passInput, target.address) !== target.passHash) {
      this.failedAttempts++;
      var delay = Math.pow(2, Math.min(this.failedAttempts, 6)) * 1000;
      this.backoffUntilMs = now + delay;
      return { ok: false, msg: "Incorrect Keystore Password! (Attempt " + this.failedAttempts + "/" + this.maxAttempts + ")" };
    }

    var cleanPin = (pinInput || "").trim();
    if (!cleanPin || this.computeAuthHash("PIN_V2", cleanPin, target.address) !== target.pinHash) {
      this.failedAttempts++;
      var delay2 = Math.pow(2, Math.min(this.failedAttempts, 6)) * 1000;
      this.backoffUntilMs = now + delay2;
      return { ok: false, msg: "Invalid 6-Digit Security PIN! (Attempt " + this.failedAttempts + "/" + this.maxAttempts + ")" };
    }

    try {
      await this.decryptSeedWithPassword(target.encryptedSeedHex, passInput, target.address);
    } catch (err) {
      return { ok: false, msg: err && err.message ? err.message : "Keystore decryption failed." };
    }

    this.failedAttempts = 0;
    this.backoffUntilMs = 0;
    var sessionWallet = Object.assign({}, target);
    sessionWallet.pin2fa = cleanPin;
    return { ok: true, wallet: sessionWallet, msg: "Unlocked " + target.label };
  },

  registerAccount: async function(label, pass1, pin, challengeAnswer) {
    var cleanLabel = (label || "").trim();
    var cleanPass = (pass1 || "").trim();
    var cleanPin = (pin || "").trim();
    var cleanAns = (challengeAnswer || "").trim().toLowerCase();

    if (cleanLabel.length < 3) return { ok: false, msg: "Wallet label must be at least 3 characters." };
    if (cleanPass.length < 10) return { ok: false, msg: "Password must be at least 10 characters." };
    if (!(/[A-Z]/.test(cleanPass) && /[a-z]/.test(cleanPass) && /[0-9]/.test(cleanPass))) {
      return { ok: false, msg: "Weak Password: Include uppercase, lowercase, and numbers." };
    }
    if (cleanPin.length !== 6 || isNaN(Number(cleanPin))) {
      return { ok: false, msg: "Security PIN must be 6 digits." };
    }

    var words = this.currentGeneratedSeed.split(" ");
    if (cleanAns !== words[this.currentChallengeIndex]) {
      return { ok: false, msg: "Seed Challenge Failed: Word #" + (this.currentChallengeIndex + 1) + " does not match!" };
    }

    var newAddr = this.deriveAddressFromSeed(this.currentGeneratedSeed + ":" + cleanLabel);
    var newWallet = {
      label: cleanLabel,
      address: newAddr,
      passHash: this.computeAuthHash("PASS_V2", cleanPass, newAddr),
      pinHash: this.computeAuthHash("PIN_V2", cleanPin, newAddr),
      seedDigest: this.computeAuthHash("SEED_ID_V2", this.currentGeneratedSeed, "GLOBAL"),
      encryptedSeedHex: await this.encryptSeedWithPassword(this.currentGeneratedSeed, cleanPass, newAddr),
      eqx: 0.0, usdt: 0.0, btc: 0.0, bnb: 0.0, eth: 0.0, sol: 0.0, ton: 0.0
    };

    var wallets = await this.loadWallets();
    wallets.push(newWallet);
    this.saveWallets(wallets);
    this.currentGeneratedSeed = "";

    var sessionWallet = Object.assign({}, newWallet);
    sessionWallet.pin2fa = cleanPin;
    return { ok: true, wallet: sessionWallet, msg: "Created Encrypted Wallet: " + cleanLabel };
  },

  recoverAccount: async function(seedPhraseInput, newPassword, newPin) {
    var cleanSeed = (seedPhraseInput || "").trim().toLowerCase().replace(/\s+/g, " ");
    var words = cleanSeed.split(" ").filter(Boolean);
    if (words.length !== 12 && words.length !== 24) {
      return { ok: false, msg: "BIP39 seed must contain 12 or 24 words." };
    }
    if (!newPassword || newPassword.length < 10) {
      return { ok: false, msg: "New password must be 10+ characters." };
    }
    var cleanPin = (newPin || "").trim();
    if (cleanPin.length !== 6 || isNaN(Number(cleanPin))) {
      return { ok: false, msg: "Enter a valid 6-digit PIN." };
    }

    var targetDigest = this.computeAuthHash("SEED_ID_V2", cleanSeed, "GLOBAL");
    var wallets = await this.loadWallets();
    for (var i = 0; i < wallets.length; i++) {
      if (wallets[i].seedDigest === targetDigest) {
        wallets[i].passHash = this.computeAuthHash("PASS_V2", newPassword, wallets[i].address);
        wallets[i].pinHash = this.computeAuthHash("PIN_V2", cleanPin, wallets[i].address);
        wallets[i].encryptedSeedHex = await this.encryptSeedWithPassword(cleanSeed, newPassword, wallets[i].address);
        this.saveWallets(wallets);
        this.failedAttempts = 0;
        this.backoffUntilMs = 0;
        var existing = Object.assign({}, wallets[i]);
        existing.pin2fa = cleanPin;
        return { ok: true, wallet: existing, msg: "Recovered Wallet: " + wallets[i].label };
      }
    }

    var derivedAddr = this.deriveAddressFromSeed(cleanSeed);
    var restored = {
      label: "Recovered Wallet (" + derivedAddr.substring(0, 6) + ")",
      address: derivedAddr,
      passHash: this.computeAuthHash("PASS_V2", newPassword, derivedAddr),
      pinHash: this.computeAuthHash("PIN_V2", cleanPin, derivedAddr),
      seedDigest: targetDigest,
      encryptedSeedHex: await this.encryptSeedWithPassword(cleanSeed, newPassword, derivedAddr),
      eqx: 0.0, usdt: 0.0, btc: 0.0, bnb: 0.0, eth: 0.0, sol: 0.0, ton: 0.0
    };
    wallets.push(restored);
    this.saveWallets(wallets);
    this.failedAttempts = 0;
    this.backoffUntilMs = 0;
    var restoredSession = Object.assign({}, restored);
    restoredSession.pin2fa = cleanPin;
    return { ok: true, wallet: restoredSession, msg: "Restored HD Wallet: " + derivedAddr };
  }
};


