'use strict';

const pendingRequestsKey = 'equinoxPendingDappRequests';
const approvedOriginsKey = 'equinoxApprovedDappOrigins';
const activeChainKey = 'equinoxActiveEvmChainId';
const defaultEquinoxChainId = '0x4b85'; // Equinox Testnet (19333)
const supportedMethods = new Set([
  'eth_requestAccounts',
  'eth_accounts',
  'eth_chainId',
  'net_version',
  'wallet_switchEthereumChain',
  'personal_sign',
]);
const supportedChains = Object.freeze({
  '0x2475': 'Equinox Mainnet',
  '0x4b85': 'Equinox Testnet',
  '0x1': 'Ethereum',
  '0x38': 'BNB Smart Chain',
  '0x89': 'Polygon',
  '0xa': 'Optimism',
  '0x2105': 'Base',
  '0xa4b1': 'Arbitrum One',
  '0xa86a': 'Avalanche C-Chain',
});

async function broadcastChainChanged(chainId) {
  try {
    const tabs = await chrome.tabs.query({});
    await Promise.all(
      tabs
        .filter((tab) => typeof tab.id === 'number')
        .map((tab) =>
          chrome.tabs.sendMessage(tab.id, {
            type: 'equinox:chain-changed',
            chainId,
          }).catch(() => {}),
        ),
    );
  } catch (error) {
    console.warn('[Equinox] Could not broadcast chainChanged:', error);
  }
}

function rpcError(code, message) {
  return { code, message };
}

async function getLocal(keys) {
  return chrome.storage.local.get(keys);
}

async function setLocal(values) {
  await chrome.storage.local.set(values);
}

function pageOriginFromSender(sender, claimedOrigin) {
  if (sender.id !== chrome.runtime.id || !sender.tab ||
      typeof sender.url !== 'string') {
    throw rpcError(4100, 'Wallet requests must originate from a web page.');
  }
  const senderOrigin = new URL(sender.url).origin;
  if (senderOrigin !== claimedOrigin) {
    throw rpcError(4100, 'The requesting page origin could not be verified.');
  }
  return senderOrigin;
}

async function queueApprovalRequest(message, sender, origin) {
  const request = {
    id: message.id,
    origin,
    method: message.method,
    params: message.params,
    tabId: sender.tab.id,
    frameId: Number.isInteger(sender.frameId) ? sender.frameId : 0,
    createdAt: Date.now(),
  };
  const state = await getLocal(pendingRequestsKey);
  const pending = (Array.isArray(state[pendingRequestsKey])
    ? state[pendingRequestsKey]
    : []).filter((item) =>
    item && Number.isInteger(item.createdAt) &&
      Date.now() - item.createdAt < 15 * 60 * 1000);
  if (pending.length > 0) {
    await setLocal({ [pendingRequestsKey]: pending });
    throw rpcError(-32002, 'Another wallet approval is already pending.');
  }
  pending.push(request);
  await setLocal({ [pendingRequestsKey]: pending });

  const popupUrl = new URL(chrome.runtime.getURL('index.html'));
  popupUrl.searchParams.set('dappRequest', 'true');
  popupUrl.searchParams.set('requestId', request.id);
  try {
    await chrome.windows.create({
      url: popupUrl.toString(),
      type: 'popup',
      width: 420,
      height: 720,
      focused: true,
    });
  } catch (error) {
    await removePendingRequest(request.id);
    throw rpcError(-32603, `Could not open wallet approval: ${error.message}`);
  }
}

async function handlePageRequest(message, sender) {
  if (!supportedMethods.has(message.method)) {
    throw rpcError(4200, 'This wallet method is not supported.');
  }
  if ((message.method === 'eth_requestAccounts' ||
      message.method === 'eth_accounts' ||
      message.method === 'eth_chainId' ||
      message.method === 'net_version') && message.params.length !== 0) {
    throw rpcError(-32602, 'This wallet method does not accept parameters.');
  }
  if (message.method === 'personal_sign' &&
      (message.params.length !== 2 ||
        message.params.some((value) => typeof value !== 'string'))) {
    throw rpcError(-32602, 'personal_sign requires message and account params.');
  }
  const origin = pageOriginFromSender(sender, message.pageOrigin);
  const state = await getLocal([approvedOriginsKey, activeChainKey]);
  const approvedOrigins = state[approvedOriginsKey] || {};
  const activeChainId = state[activeChainKey] || defaultEquinoxChainId;

  if (message.method === 'eth_chainId') {
    return { ok: true, completed: true, result: activeChainId };
  }
  if (message.method === 'net_version') {
    return {
      ok: true,
      completed: true,
      result: String(parseInt(activeChainId, 16)),
    };
  }
  if (message.method === 'eth_accounts') {
    return {
      ok: true,
      completed: true,
      result: approvedOrigins[origin] || [],
    };
  }
  if (message.method !== 'eth_requestAccounts' &&
      !Object.prototype.hasOwnProperty.call(approvedOrigins, origin)) {
    throw rpcError(4100, 'Connect this site to the wallet before requesting access.');
  }
  if (message.method === 'wallet_switchEthereumChain') {
    const chainId = message.params[0]?.chainId;
    if (typeof chainId !== 'string' ||
        !Object.prototype.hasOwnProperty.call(supportedChains, chainId.toLowerCase())) {
      throw rpcError(4902, 'This EVM network is not supported by Equinox Wallet.');
    }
  }

  await queueApprovalRequest(message, sender, origin);
  return { ok: true, completed: false };
}

async function removePendingRequest(requestId) {
  const state = await getLocal(pendingRequestsKey);
  const pending = Array.isArray(state[pendingRequestsKey])
    ? state[pendingRequestsKey]
    : [];
  await setLocal({
    [pendingRequestsKey]: pending.filter((request) => request.id !== requestId),
  });
}

async function deliverPageResponse(request, response) {
  try {
    await chrome.tabs.sendMessage(
      request.tabId,
      {
        type: 'equinox:dapp-response',
        id: request.id,
        result: response.result,
        error: response.error,
      },
      { frameId: request.frameId },
    );
    if (response.chainId) {
      await chrome.tabs.sendMessage(
        request.tabId,
        {
          type: 'equinox:chain-changed',
          chainId: response.chainId,
        },
        { frameId: request.frameId },
      );
    }
  } catch (error) {
    console.warn('[Equinox] Could not return the dApp response:', error);
  }
}

async function handleApprovalResponse(message, sender) {
  if (sender.id !== chrome.runtime.id ||
      typeof sender.url !== 'string' ||
      !sender.url.startsWith(chrome.runtime.getURL('index.html'))) {
    throw rpcError(4100, 'Only the Equinox wallet window can approve requests.');
  }
  const state = await getLocal([pendingRequestsKey, approvedOriginsKey]);
  const pending = Array.isArray(state[pendingRequestsKey])
    ? state[pendingRequestsKey]
    : [];
  const request = pending.find((item) => item.id === message.requestId);
  if (!request) throw rpcError(4900, 'This wallet request is no longer pending.');

  let response;
  if (message.approved !== true) {
    response = {
      error: message.error ||
        rpcError(4001, 'The user rejected the wallet request.'),
    };
  } else if (request.method === 'eth_requestAccounts') {
    const accounts = message.result;
    if (!Array.isArray(accounts) || accounts.length !== 1 ||
        typeof accounts[0] !== 'string' ||
        !/^0x[0-9a-fA-F]{40}$/.test(accounts[0])) {
      throw rpcError(-32603, 'The wallet returned an invalid EVM account.');
    }
    const origins = state[approvedOriginsKey] || {};
    origins[request.origin] = accounts;
    await setLocal({ [approvedOriginsKey]: origins });
    response = { result: accounts };
  } else if (request.method === 'personal_sign') {
    if (typeof message.result !== 'string' ||
        !/^0x[0-9a-fA-F]{130}$/.test(message.result)) {
      throw rpcError(-32603, 'The wallet returned an invalid signature.');
    }
    response = { result: message.result };
  } else if (request.method === 'wallet_switchEthereumChain') {
    const requestedChainId = request.params[0]?.chainId?.toLowerCase();
    if (requestedChainId !== message.chainId ||
        !Object.prototype.hasOwnProperty.call(supportedChains, requestedChainId)) {
      throw rpcError(-32603, 'The selected network does not match the request.');
    }
    await setLocal({ [activeChainKey]: requestedChainId });
    await broadcastChainChanged(requestedChainId);
    response = { result: null, chainId: requestedChainId };
  } else {
    throw rpcError(4200, 'This wallet request is not supported.');
  }

  await setLocal({
    [pendingRequestsKey]: pending.filter((item) => item.id !== request.id),
  });
  await deliverPageResponse(request, response);
  return { ok: true };
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (message?.type === 'equinox:dapp-request') {
    if (typeof message.id !== 'string' ||
        !/^[a-zA-Z0-9-]{1,80}$/.test(message.id) ||
        typeof message.method !== 'string' ||
        !Array.isArray(message.params) ||
        JSON.stringify(message.params).length > 16384) {
      sendResponse({
        ok: false,
        error: rpcError(-32600, 'Invalid wallet request.'),
      });
      return false;
    }
    handlePageRequest(message, sender)
      .then(sendResponse)
      .catch((error) => {
        sendResponse({
          ok: false,
          error: error && typeof error.code === 'number'
            ? error
            : rpcError(-32603, 'The wallet could not process this request.'),
        });
      });
    return true;
  }

  if (message?.type === 'equinox:dapp-approval') {
    handleApprovalResponse(message, sender)
      .then(sendResponse)
      .catch((error) => {
        sendResponse({
          ok: false,
          error: error && typeof error.code === 'number'
            ? error
            : rpcError(-32603, 'The wallet could not complete the approval.'),
        });
      });
    return true;
  }

  if (message?.type === 'equinox:network-switched') {
    if (sender.id !== chrome.runtime.id) {
      sendResponse({ ok: false, error: rpcError(4100, 'Unauthorized network switch.') });
      return false;
    }
    const chainId = typeof message.chainId === 'string'
      ? message.chainId.toLowerCase()
      : '';
    if (!Object.prototype.hasOwnProperty.call(supportedChains, chainId)) {
      sendResponse({ ok: false, error: rpcError(4902, 'Unsupported chain ID.') });
      return false;
    }
    setLocal({ [activeChainKey]: chainId })
      .then(() => broadcastChainChanged(chainId))
      .then(() => sendResponse({ ok: true, chainId }))
      .catch((error) => {
        sendResponse({
          ok: false,
          error: rpcError(-32603, error?.message || 'Could not update active network.'),
        });
      });
    return true;
  }
  return false;
});
