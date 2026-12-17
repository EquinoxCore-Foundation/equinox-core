import 'package:flutter/material.dart';
import 'eqx_clean_merchant_tab.dart';
import 'eqx_multichain_vault.dart';
import 'services/network_controller.dart';

class EqxMultiChainSheet extends StatefulWidget {
  const EqxMultiChainSheet({super.key});

  @override
  State<EqxMultiChainSheet> createState() => _EqxMultiChainSheetState();
}

class _EqxMultiChainSheetState extends State<EqxMultiChainSheet> {
  bool _loading = true;
  List<ChainBalance> _balances = [];
  String? _error;

  @override
  void initState() {
    super.initState();
    NetworkController.instance.addListener(_onNetworkChanged);
    _loadVault();
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    setState(() {
      _balances = [];
      _error = null;
      _loading = true;
    });
    _loadVault();
  }

  Future<void> _loadVault() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      final list = await EqxMultiChainVault.fetchAllBalances(
        addrs,
        networkConfig: config,
      );
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _balances = list;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.toString();
        _loading = false;
      });
    }
  }

  void _openLockedReceive(ChainBalance item) {
    final code = ReceiveAssetCatalog.resolveCode(
      chainName: item.chainName,
      symbol: item.symbol,
    );
    showSingleCoinLockedReceiveSheet(context, initialChain: code);
  }

  @override
  Widget build(BuildContext context) {
    return Container(
      constraints: BoxConstraints(
        maxHeight: MediaQuery.of(context).size.height * 0.85,
      ),
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 20),
      decoration: const BoxDecoration(
        color: Color(0xFF0B1120),
        borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Multi-Chain Sovereign Vault',
                      style: TextStyle(
                          color: Colors.white,
                          fontSize: 16,
                          fontWeight: FontWeight.bold),
                    ),
                    Text(
                      'Hardware Encrypted BIP-39 • Single-Coin Locked Receive',
                      style: TextStyle(color: Color(0xFF00E5A0), fontSize: 11),
                    ),
                  ],
                ),
              ),
              IconButton(
                onPressed: _loadVault,
                icon: const Icon(Icons.refresh, color: Colors.white70),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Container(
            width: double.infinity,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
            decoration: BoxDecoration(
              color: const Color(0xFF0E221B),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                  color: const Color(0xFF00E5A0).withValues(alpha: 0.3)),
            ),
            child: const Row(
              children: [
                Icon(Icons.lock_rounded, color: Color(0xFF00E5A0), size: 15),
                SizedBox(width: 8),
                Expanded(
                  child: Text(
                    'Select an asset to open its Single-Coin Locked QR & verified deposit address.',
                    style: TextStyle(color: Colors.white70, fontSize: 11),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          if (_loading)
            const Padding(
              padding: EdgeInsets.all(28),
              child: CircularProgressIndicator(color: Color(0xFF00E5A0)),
            )
          else if (_error != null)
            Text(_error!, style: const TextStyle(color: Colors.redAccent))
          else
            Flexible(
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: _balances.map((item) {
                    final code = ReceiveAssetCatalog.resolveCode(
                      chainName: item.chainName,
                      symbol: item.symbol,
                    );
                    return Padding(
                      padding: const EdgeInsets.only(bottom: 10),
                      child: Material(
                        color: const Color(0xFF131C31),
                        borderRadius: BorderRadius.circular(14),
                        child: InkWell(
                          key: ValueKey('multichain-row-$code-${item.chainName}'),
                          borderRadius: BorderRadius.circular(14),
                          onTap: item.address.isEmpty
                              ? null
                              : () => _openLockedReceive(item),
                          child: Container(
                            padding: const EdgeInsets.all(12),
                            decoration: BoxDecoration(
                              borderRadius: BorderRadius.circular(14),
                              border: Border.all(color: const Color(0xFF1E293B)),
                            ),
                            child: Row(
                              children: [
                                CircleAvatar(
                                  radius: 18,
                                  backgroundColor: const Color(0xFF1E293B),
                                  child: Text(
                                    item.symbol,
                                    style: const TextStyle(
                                        color: Colors.amber,
                                        fontSize: 10,
                                        fontWeight: FontWeight.bold),
                                  ),
                                ),
                                const SizedBox(width: 12),
                                Expanded(
                                  child: Column(
                                    crossAxisAlignment: CrossAxisAlignment.start,
                                    children: [
                                      Text(
                                        '${item.chainName} (${item.status})',
                                        style: const TextStyle(
                                            color: Colors.white,
                                            fontWeight: FontWeight.bold,
                                            fontSize: 13),
                                      ),
                                      const SizedBox(height: 2),
                                      Text(
                                        item.address.length > 18
                                            ? '${item.address.substring(0, 10)}...${item.address.substring(item.address.length - 8)}'
                                            : (item.address.isEmpty
                                                ? 'Verification required'
                                                : item.address),
                                        style: const TextStyle(
                                            color: Colors.white54,
                                            fontSize: 11,
                                            fontFamily: 'monospace'),
                                      ),
                                    ],
                                  ),
                                ),
                                Column(
                                  crossAxisAlignment: CrossAxisAlignment.end,
                                  children: [
                                    Text(
                                      '${item.balance} ${item.symbol}',
                                      style: const TextStyle(
                                          color: Color(0xFF00E5A0),
                                          fontWeight: FontWeight.bold,
                                          fontSize: 12),
                                    ),
                                    if (item.address.isNotEmpty)
                                      const Padding(
                                        padding: EdgeInsets.only(top: 4),
                                        child: Row(
                                          mainAxisSize: MainAxisSize.min,
                                          children: [
                                            Icon(Icons.lock_rounded,
                                                size: 12,
                                                color: Color(0xFF38BDF8)),
                                            SizedBox(width: 4),
                                            Text(
                                              'Receive QR',
                                              style: TextStyle(
                                                  color: Color(0xFF38BDF8),
                                                  fontSize: 11,
                                                  fontWeight: FontWeight.w600),
                                            ),
                                          ],
                                        ),
                                      ),
                                  ],
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    );
                  }).toList(),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
