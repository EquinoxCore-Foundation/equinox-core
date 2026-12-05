// Equinox Core (EQX) — Zero-Fee Merchant POS & Air-Gapped Offline Signing Engine
window.EquinoxMerchantPOS = {
    generateInvoiceURI: function(address, amountEQX, memo) {
        const cleanMemo = encodeURIComponent(memo || "Equinox_POS");
        const chainId = (window.EQX_NETWORK && window.EQX_NETWORK.chainId) || 19333;
        return `equinox:${address}?amount=${amountEQX}&memo=${cleanMemo}&chain=${chainId}`;
    },
    createOfflineUnsignedPayload: function(fromAddr, toAddr, amountEQX, nonce) {
        const chainId = (window.EQX_NETWORK && window.EQX_NETWORK.chainId) || 19333;
        return JSON.stringify({
            protocol: "EQX_AIRGAP_V1",
            chain_id: chainId,
            from: fromAddr,
            to: toAddr,
            amount_atomic: Math.round(parseFloat(amountEQX) * 100000000),
            nonce: nonce || Date.now(),
            status: "UNSIGNED_RAW_UTXO"
        }, null, 2);
    }
};
console.log("[EQX] Merchant POS & Air-Gapped Signing Module Loaded.");
