(() => {
  'use strict';

  const pending = new Map();
  const listeners = new Map();
  const supportedMethods = new Set([
    'eth_requestAccounts',
    'eth_accounts',
    'eth_chainId',
    'net_version',
    'wallet_switchEthereumChain',
    'personal_sign',
  ]);
  function createUuid() {
    if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, '0'));
    return [
      hex.slice(0, 4).join(''),
      hex.slice(4, 6).join(''),
      hex.slice(6, 8).join(''),
      hex.slice(8, 10).join(''),
      hex.slice(10).join(''),
    ].join('-');
  }
  const walletInfo = Object.freeze({
    uuid: createUuid(),
    name: 'Equinox Super Wallet',
    icon: 'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"%3E%3Crect width="64" height="64" rx="18" fill="%23070A10"/%3E%3Ccircle cx="32" cy="32" r="22" fill="%2310B981"/%3E%3Ctext x="32" y="40" text-anchor="middle" font-family="sans-serif" font-size="26" font-weight="700" fill="%23070A10"%3EE%3C/text%3E%3C/svg%3E',
    rdns: 'io.equinox.wallet',
  });
  let chainId = '0x4b85'; // Default: Equinox Testnet (19333)
  let selectedAddress = null;
  let connectionAnnounced = false;

  function announceConnected() {
    if (connectionAnnounced) return;
    connectionAnnounced = true;
    emit('connect', { chainId });
  }

  function emit(eventName, ...args) {
    const callbacks = listeners.get(eventName);
    if (!callbacks) return;
    for (const callback of [...callbacks]) {
      try {
        callback(...args);
      } catch (error) {
        console.error('[Equinox] Provider event listener failed:', error);
      }
    }
  }

  function request(args) {
    if (!args || typeof args.method !== 'string' ||
        !supportedMethods.has(args.method)) {
      return Promise.reject(Object.assign(
        new Error('Unsupported or invalid provider method.'),
        { code: 4200 },
      ));
    }
    const params = args.params === undefined ? [] : args.params;
    if (!Array.isArray(params)) {
      return Promise.reject(Object.assign(
        new Error('Provider request params must be an array.'),
        { code: -32602 },
      ));
    }

    const id = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject, method: args.method });
      window.postMessage({
        target: 'equinox:content',
        type: 'request',
        id,
        method: args.method,
        params,
      }, window.location.origin);
    });
  }

  const provider = {
    isEquinox: true,
    isMetaMask: false,
    get chainId() { return chainId; },
    get networkVersion() { return String(parseInt(chainId, 16)); },
    get selectedAddress() { return selectedAddress; },
    isConnected() { return true; },
    request,
    on(eventName, callback) {
      if (typeof callback !== 'function') return provider;
      const callbacks = listeners.get(eventName) || new Set();
      callbacks.add(callback);
      listeners.set(eventName, callbacks);
      return provider;
    },
    addListener(eventName, callback) {
      return provider.on(eventName, callback);
    },
    removeListener(eventName, callback) {
      listeners.get(eventName)?.delete(callback);
      return provider;
    },
    off(eventName, callback) {
      return provider.removeListener(eventName, callback);
    },
    once(eventName, callback) {
      const onceCallback = (...args) => {
        provider.removeListener(eventName, onceCallback);
        callback(...args);
      };
      return provider.on(eventName, onceCallback);
    },
  };

  window.addEventListener('message', (event) => {
    if (event.source !== window || event.origin !== window.location.origin) {
      return;
    }
    const message = event.data;
    if (!message || message.target !== 'equinox:inpage') return;

    if (message.type === 'chainChanged' && typeof message.chainId === 'string') {
      chainId = message.chainId;
      emit('chainChanged', chainId);
      announceConnected();
      return;
    }

    if (message.type !== 'response' || typeof message.id !== 'string') return;
    const requestInfo = pending.get(message.id);
    if (!requestInfo) return;
    pending.delete(message.id);
    if (message.error) {
      const error = new Error(
        typeof message.error.message === 'string'
          ? message.error.message
          : 'The wallet request failed.',
      );
      if (Number.isInteger(message.error.code)) error.code = message.error.code;
      if (message.error.data !== undefined) error.data = message.error.data;
      requestInfo.reject(error);
      return;
    }

    if (requestInfo.method === 'eth_chainId' &&
        typeof message.result === 'string') {
      chainId = message.result;
      announceConnected();
    } else if (requestInfo.method === 'net_version' &&
        typeof message.result === 'string') {
      const parsedNetId = Number.parseInt(message.result, 10);
      if (Number.isFinite(parsedNetId) && parsedNetId > 0) {
        chainId = `0x${parsedNetId.toString(16)}`;
      }
      announceConnected();
    } else if ((requestInfo.method === 'eth_requestAccounts' ||
        requestInfo.method === 'eth_accounts') && Array.isArray(message.result)) {
      const previousAddress = selectedAddress;
      selectedAddress = message.result[0] || null;
      emit('accountsChanged', message.result);
      if (!previousAddress && selectedAddress) announceConnected();
    }
    requestInfo.resolve(message.result);
  });

  if (!window.ethereum) {
    Object.defineProperty(window, 'ethereum', {
      value: provider,
      configurable: false,
      enumerable: true,
      writable: false,
    });
  }

  function announceProvider() {
    window.dispatchEvent(new CustomEvent('eip6963:announceProvider', {
      detail: { info: walletInfo, provider },
    }));
  }

  window.addEventListener('eip6963:requestProvider', announceProvider);
  announceProvider();
})();
