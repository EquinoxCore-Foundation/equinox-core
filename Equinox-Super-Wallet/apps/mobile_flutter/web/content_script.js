(() => {
  'use strict';

  const allowedMethods = new Set([
    'eth_requestAccounts',
    'eth_accounts',
    'eth_chainId',
    'net_version',
    'wallet_switchEthereumChain',
    'personal_sign',
  ]);
  const maxRequestSize = 16384;

  function postToPage(message) {
    window.postMessage({
      target: 'equinox:inpage',
      ...message,
    }, window.location.origin);
  }

  function injectProvider() {
    if (!document.documentElement) {
      requestAnimationFrame(injectProvider);
      return;
    }
    const script = document.createElement('script');
    script.src = chrome.runtime.getURL('inpage.js');
    script.async = false;
    script.onload = () => script.remove();
    script.onerror = () => {
      script.remove();
      console.error('[Equinox] Could not inject the dApp provider.');
    };
    document.documentElement.appendChild(script);
  }

  window.addEventListener('message', (event) => {
    if (event.source !== window || event.origin !== window.location.origin) {
      return;
    }
    const message = event.data;
    if (!message || message.target !== 'equinox:content' ||
        message.type !== 'request') {
      return;
    }
    if (typeof message.id !== 'string' || message.id.length > 80 ||
        typeof message.method !== 'string' ||
        !allowedMethods.has(message.method) ||
        !Array.isArray(message.params)) {
      postToPage({
        type: 'response',
        id: message.id,
        error: { code: -32600, message: 'Invalid wallet request.' },
      });
      return;
    }

    let serialized;
    try {
      serialized = JSON.stringify(message.params);
    } catch (_) {
      postToPage({
        type: 'response',
        id: message.id,
        error: { code: -32602, message: 'Invalid wallet request params.' },
      });
      return;
    }
    if (serialized.length > maxRequestSize) {
      postToPage({
        type: 'response',
        id: message.id,
        error: { code: -32602, message: 'Wallet request is too large.' },
      });
      return;
    }

    chrome.runtime.sendMessage({
      type: 'equinox:dapp-request',
      id: message.id,
      method: message.method,
      params: message.params,
      pageOrigin: window.location.origin,
    }).then((response) => {
      if (!response || response.ok !== true) {
        postToPage({
          type: 'response',
          id: message.id,
          error: response?.error || {
            code: -32603,
            message: 'The wallet could not process this request.',
          },
        });
        return;
      }
      if (response.completed) {
        postToPage({
          type: 'response',
          id: message.id,
          result: response.result,
        });
      }
    }).catch((error) => {
      postToPage({
        type: 'response',
        id: message.id,
        error: {
          code: -32603,
          message: error?.message || 'The wallet extension is unavailable.',
        },
      });
    });
  });

  chrome.runtime.onMessage.addListener((message) => {
    if (!message || message.type !== 'equinox:dapp-response') return;
    postToPage({
      type: 'response',
      id: message.id,
      result: message.result,
      error: message.error,
    });
  });

  chrome.runtime.onMessage.addListener((message) => {
    if (!message || message.type !== 'equinox:chain-changed' ||
        typeof message.chainId !== 'string') {
      return;
    }
    postToPage({ type: 'chainChanged', chainId: message.chainId });
  });

  injectProvider();
})();
