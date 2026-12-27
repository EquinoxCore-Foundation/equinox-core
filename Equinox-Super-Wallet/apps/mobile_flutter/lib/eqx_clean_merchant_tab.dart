import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'eqx_multichain_vault.dart';
import 'services/network_controller.dart';

/// Immutable specification for a single Receive asset & its exact network binding.
class ReceiveAssetSpec {
  const ReceiveAssetSpec({
    required this.code,
    required this.symbol,
    required this.title,
    required this.networkLabel,
    required this.addressFamily,
    required this.accentColor,
    this.evmChainId,
    this.supportsAmountAndMemoUri = true,
  });

  final String code;
  final String symbol;
  final String title;
  final String networkLabel;
  final String addressFamily;
  final Color accentColor;
  final int? evmChainId;
  final bool supportsAmountAndMemoUri;
}

class ReceiveAssetCatalog {
  ReceiveAssetCatalog._();

  static List<ReceiveAssetSpec> all(EquinoxNetworkConfig config) {
    final isTestnet = config.network == EquinoxNetwork.testnet;
    final eqxNet = isTestnet
        ? 'Equinox Testnet (Chain ID ${config.chainId})'
        : 'Equinox Mainnet (Chain ID ${config.chainId})';
    return [
      ReceiveAssetSpec(
        code: 'EQX',
        symbol: config.symbol,
        title: 'Equinox',
        networkLabel: eqxNet,
        addressFamily: 'Equinox Base58Check',
        accentColor: const Color(0xFFF59E0B),
      ),
      const ReceiveAssetSpec(
        code: 'BTC',
        symbol: 'BTC',
        title: 'Bitcoin',
        networkLabel: 'Bitcoin Mainnet (Bech32)',
        addressFamily: 'Bitcoin Native SegWit',
        accentColor: Color(0xFFF7931A),
      ),
      const ReceiveAssetSpec(
        code: 'ETH',
        symbol: 'ETH',
        title: 'Ethereum',
        networkLabel: 'Ethereum Mainnet (Chain 1)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF627EEA),
        evmChainId: 1,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'BNB',
        symbol: 'BNB',
        title: 'BNB Smart Chain',
        networkLabel: 'BNB Smart Chain (BEP-20 • Chain 56)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFFF3BA2F),
        evmChainId: 56,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'POL',
        symbol: 'POL',
        title: 'Polygon',
        networkLabel: 'Polygon PoS (Chain 137)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF8B5CF6),
        evmChainId: 137,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'ARB',
        symbol: 'ETH',
        title: 'Arbitrum One',
        networkLabel: 'Arbitrum One L2 (Chain 42161)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF28A0F0),
        evmChainId: 42161,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'BASE',
        symbol: 'ETH',
        title: 'Base',
        networkLabel: 'Base Mainnet L2 (Chain 8453)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF0052FF),
        evmChainId: 8453,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'OP',
        symbol: 'ETH',
        title: 'Optimism',
        networkLabel: 'OP Mainnet L2 (Chain 10)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFFFF0420),
        evmChainId: 10,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'AVAX',
        symbol: 'AVAX',
        title: 'Avalanche C-Chain',
        networkLabel: 'Avalanche C-Chain (Chain 43114)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFFE84142),
        evmChainId: 43114,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'SOL',
        symbol: 'SOL',
        title: 'Solana',
        networkLabel: 'Solana Mainnet (SPL)',
        addressFamily: 'Solana Ed25519',
        accentColor: Color(0xFF14F195),
      ),
      const ReceiveAssetSpec(
        code: 'TON',
        symbol: 'TON',
        title: 'TON',
        networkLabel: 'The Open Network (TON)',
        addressFamily: 'TON Non-Bounceable',
        accentColor: Color(0xFF0098EA),
      ),
      const ReceiveAssetSpec(
        code: 'DOT',
        symbol: 'DOT',
        title: 'Polkadot (DOT)',
        networkLabel: 'Polkadot Network',
        addressFamily: 'Polkadot SS58',
        accentColor: Color(0xFFE6007A),
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'ARB-USDT',
        symbol: 'USDT',
        title: 'Arbitrum One USDT',
        networkLabel: 'Arbitrum One (ERC-20 • Chain 42161)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF26A17B),
        evmChainId: 42161,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'BSC-USDT',
        symbol: 'USDT',
        title: 'BNB Smart Chain USDT',
        networkLabel: 'BNB Smart Chain (BEP-20 • Chain 56)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF26A17B),
        evmChainId: 56,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'POL-USDT',
        symbol: 'USDT',
        title: 'Polygon USDT',
        networkLabel: 'Polygon PoS (Chain 137)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF26A17B),
        evmChainId: 137,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'USDT',
        symbol: 'USDT',
        title: 'Ethereum USDT',
        networkLabel: 'Ethereum Mainnet (ERC-20 • Chain 1)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF26A17B),
        evmChainId: 1,
        supportsAmountAndMemoUri: false,
      ),
      const ReceiveAssetSpec(
        code: 'USDC',
        symbol: 'USDC',
        title: 'Ethereum USDC',
        networkLabel: 'Ethereum Mainnet (ERC-20 • Chain 1)',
        addressFamily: 'EVM (0x)',
        accentColor: Color(0xFF2775CA),
        evmChainId: 1,
        supportsAmountAndMemoUri: false,
      ),
    ];
  }

  /// Resolves a canonical Receive code from either a dashboard [ChainBalance] or code string.
  static String resolveCode({
    required String chainName,
    required String symbol,
  }) {
    final name = chainName.trim().toLowerCase();
    final sym = symbol.trim().toUpperCase();
    if (name == 'bitcoin' || sym == 'BTC') return 'BTC';
    if (name == 'solana' || sym == 'SOL') return 'SOL';
    if (name.contains('polkadot') || name.contains('polka') || sym == 'DOT') {
      return 'DOT';
    }
    if (name == 'ton' || sym == 'TON') return 'TON';
    if (name.contains('equinox') || sym == 'EQX' || sym == 'TEQX') return 'EQX';
    if (name.contains('arbitrum') && sym == 'USDT') return 'ARB-USDT';
    if ((name.contains('bnb') || name.contains('bsc')) && sym == 'USDT') {
      return 'BSC-USDT';
    }
    if (name.contains('polygon') && sym == 'USDT') return 'POL-USDT';
    if (sym == 'USDT') return 'USDT';
    if (sym == 'USDC') return 'USDC';
    if (name.startsWith('arbitrum') || sym == 'ARB') return 'ARB';
    if (name.contains('bnb') || sym == 'BNB') return 'BNB';
    if (name.contains('polygon') || sym == 'POL') return 'POL';
    if (name == 'base' || sym == 'BASE') return 'BASE';
    if (name.contains('optimism') || sym == 'OP') return 'OP';
    if (name.contains('avalanche') || sym == 'AVAX') return 'AVAX';
    return 'ETH';
  }

  static ReceiveAssetSpec? findByCode(
    String? rawCode,
    EquinoxNetworkConfig config,
  ) {
    final norm = rawCode?.trim().toUpperCase();
    if (norm == null || norm.isEmpty) return null;
    if (norm == 'TEQX') {
      return all(config).firstWhere((a) => a.code == 'EQX');
    }
    for (final item in all(config)) {
      if (item.code == norm) return item;
    }
    return null;
  }

  static String addressFor(ReceiveAssetSpec asset, MultiChainAddresses addrs) {
    switch (asset.code) {
      case 'EQX':
        return addrs.eqxAddress;
      case 'BTC':
        return addrs.bitcoinAddress;
      case 'SOL':
        return addrs.solanaAddress;
      case 'TON':
        return addrs.tonAddress;
      case 'DOT':
        return addrs.polkadotAddress;
      default:
        return addrs.evmAddress;
    }
  }

  static String publicKeyFor(ReceiveAssetSpec asset, MultiChainAddresses addrs) {
    switch (asset.code) {
      case 'EQX':
        return addrs.eqxPublicKeyHex;
      case 'BTC':
        return addrs.bitcoinPublicKeyHex;
      case 'SOL':
        return addrs.solanaPublicKeyHex;
      case 'TON':
        return addrs.tonPublicKeyHex;
      case 'DOT':
        return addrs.polkadotPublicKeyHex;
      default:
        return addrs.evmPublicKeyHex;
    }
  }

  /// Verifies that [address] strictly conforms to the expected format for [asset].
  static bool isValidAddressForAsset(
    ReceiveAssetSpec asset,
    String address,
    EquinoxNetworkConfig config,
  ) {
    final a = address.trim();
    if (a.isEmpty) return false;
    switch (asset.code) {
      case 'EQX':
        return config.network == EquinoxNetwork.testnet
            ? a.startsWith('teqx')
            : (a.startsWith('eqx') || a.startsWith('E'));
      case 'BTC':
        return a.startsWith('bc1') && a.length >= 26;
      case 'SOL':
        return a.length >= 32 && a.length <= 44 && !a.startsWith('0x');
      case 'TON':
        return (a.startsWith('UQ') || a.startsWith('EQ')) && a.length >= 40;
      case 'DOT':
        return a.startsWith('1') && a.length >= 44 && a.length <= 50;
      default:
        return RegExp(r'^0x[0-9a-fA-F]{40}$').hasMatch(a);
    }
  }
}

/// Opens a Single-Coin Locked Receive bottom sheet for any asset code or generic picker.
Future<void> showSingleCoinLockedReceiveSheet(
  BuildContext context, {
  String? initialChain,
}) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    backgroundColor: const Color(0xFF09090B),
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
    ),
    builder: (ctx) => SizedBox(
      height: MediaQuery.of(ctx).size.height * 0.86,
      child: Column(
        children: [
          const SizedBox(height: 10),
          Container(
            width: 42,
            height: 4,
            decoration: BoxDecoration(
              color: Colors.white24,
              borderRadius: BorderRadius.circular(4),
            ),
          ),
          Expanded(child: EqxCleanMerchantTab(initialChain: initialChain)),
        ],
      ),
    ),
  );
}

class EqxCleanMerchantTab extends StatefulWidget {
  const EqxCleanMerchantTab({super.key, this.initialChain});

  final String? initialChain;

  @override
  State<EqxCleanMerchantTab> createState() => _EqxCleanMerchantTabState();
}

class _EqxCleanMerchantTabState extends State<EqxCleanMerchantTab> {
  String? _lockedCode;
  bool _externallyLocked = false;
  MultiChainAddresses? _addrs;
  String? _verificationError;
  bool _checking = false;
  int _lastNetworkEpoch = NetworkController.instance.cacheEpoch;

  final TextEditingController _amountCtrl = TextEditingController();
  final TextEditingController _memoCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    final config = NetworkController.instance.config;
    final resolved = ReceiveAssetCatalog.findByCode(widget.initialChain, config);
    if (resolved != null) {
      _lockedCode = resolved.code;
      _externallyLocked = true;
    }
    NetworkController.instance.addListener(_onNetworkChanged);
    _initAddresses();
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _amountCtrl.dispose();
    _memoCtrl.dispose();
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    final controller = NetworkController.instance;
    if (controller.cacheEpoch == _lastNetworkEpoch) {
      setState(() {});
      return;
    }
    _lastNetworkEpoch = controller.cacheEpoch;
    setState(() {
      _addrs = null;
      _verificationError = null;
    });
    _initAddresses();
  }

  Future<void> _initAddresses() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() {
          _addrs = addrs;
          _verificationError = null;
        });
      }
    } catch (error) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() {
          _addrs = null;
          _verificationError =
              'Deposit address blocked: cryptographic verification failed ($error).';
        });
      }
    }
  }

  ReceiveAssetSpec? get _lockedAsset {
    final config = NetworkController.instance.config;
    return ReceiveAssetCatalog.findByCode(_lockedCode, config);
  }

  String _activeAddress(ReceiveAssetSpec asset) {
    if (_addrs == null || _verificationError != null) return '';
    final config = NetworkController.instance.config;
    final addr = ReceiveAssetCatalog.addressFor(asset, _addrs!);
    if (!ReceiveAssetCatalog.isValidAddressForAsset(asset, addr, config)) {
      return '';
    }
    return addr;
  }

  String _activePublicKeyHex(ReceiveAssetSpec asset) {
    if (_addrs == null || _verificationError != null) return '';
    return ReceiveAssetCatalog.publicKeyFor(asset, _addrs!);
  }

  String _paymentUri(ReceiveAssetSpec asset) {
    final addr = _activeAddress(asset);
    if (addr.isEmpty) return '';
    final config = NetworkController.instance.config;
    final amt = _amountCtrl.text.trim();
    final memo = Uri.encodeComponent(_memoCtrl.text.trim());
    switch (asset.code) {
      case 'EQX':
        return amt.isEmpty
            ? 'equinox:$addr?chain=${config.chainId}${memo.isNotEmpty ? '&memo=$memo' : ''}'
            : 'equinox:$addr?amount=$amt&chain=${config.chainId}${memo.isNotEmpty ? '&memo=$memo' : ''}';
      case 'BTC':
        if (amt.isEmpty && memo.isEmpty) return 'bitcoin:$addr';
        final params = <String>[
          if (amt.isNotEmpty) 'amount=$amt',
          if (memo.isNotEmpty) 'message=$memo',
        ].join('&');
        return 'bitcoin:$addr?$params';
      case 'SOL':
        if (amt.isEmpty && memo.isEmpty) return 'solana:$addr';
        final params = <String>[
          if (amt.isNotEmpty) 'amount=$amt',
          if (memo.isNotEmpty) 'memo=$memo',
        ].join('&');
        return 'solana:$addr?$params';
      case 'TON':
        if (amt.isEmpty && memo.isEmpty) return 'ton://transfer/$addr';
        final params = <String>[
          if (amt.isNotEmpty) 'amount=$amt',
          if (memo.isNotEmpty) 'text=$memo',
        ].join('&');
        return 'ton://transfer/$addr?$params';
      case 'DOT':
        return 'polkadot:$addr';
      default:
        final chainId = asset.evmChainId ?? 1;
        return chainId == 1 ? 'ethereum:$addr' : 'ethereum:$addr@$chainId';
    }
  }

  void _lockAsset(ReceiveAssetSpec asset) {
    _amountCtrl.clear();
    _memoCtrl.clear();
    setState(() {
      _lockedCode = asset.code;
    });
  }

  void _unlockToPicker() {
    if (_externallyLocked) return;
    _amountCtrl.clear();
    _memoCtrl.clear();
    setState(() {
      _lockedCode = null;
    });
  }

  Future<void> _copyLockedAddress(ReceiveAssetSpec asset) async {
    final addr = _activeAddress(asset);
    if (addr.isEmpty) return;
    await Clipboard.setData(ClipboardData(text: addr));
    HapticFeedback.lightImpact();
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        behavior: SnackBarBehavior.floating,
        content: Text(
          '${asset.title} (${asset.networkLabel}) address copied',
          style:
              const TextStyle(color: Colors.white, fontWeight: FontWeight.w600),
        ),
        backgroundColor: const Color(0xFF1F2430),
      ),
    );
  }

  Future<void> _checkOnChainPayment(ReceiveAssetSpec asset) async {
    if (_addrs == null) return;
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    setState(() => _checking = true);
    try {
      final list = await EqxMultiChainVault.fetchAllBalances(
        _addrs!,
        networkConfig: config,
      );
      final match = list.where((b) {
        if (asset.code == 'EQX') {
          return b.symbol == config.symbol || b.symbol == 'EQX';
        }
        return ReceiveAssetCatalog.resolveCode(
              chainName: b.chainName,
              symbol: b.symbol,
            ) ==
            asset.code;
      }).firstOrNull;
      final balance = match?.balance;
      final displaySymbol = asset.symbol;
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _checking = false);
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            behavior: SnackBarBehavior.floating,
            content: Text(
              balance == null
                  ? 'No $displaySymbol balance data available. This does not verify an invoice payment.'
                  : 'Balance observed: $balance $displaySymbol. This does not verify an invoice payment.',
            ),
            backgroundColor: const Color(0xFF1F2430),
          ),
        );
      }
    } catch (_) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _checking = false);
        ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(
            behavior: SnackBarBehavior.floating,
            content: Text(
                'Unable to load balance. No invoice payment was verified.'),
          ),
        );
      }
    }
  }

  Widget _buildAssetPicker(EquinoxNetworkConfig config) {
    final assets = ReceiveAssetCatalog.all(config);
    return Align(
      alignment: Alignment.topCenter,
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 32),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 440),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: const Color(0xFF13151C),
                  borderRadius: BorderRadius.circular(18),
                  border:
                      Border.all(color: Colors.white.withValues(alpha: 0.08)),
                ),
                child: const Row(
                  children: [
                    Icon(Icons.lock_outline_rounded,
                        color: Color(0xFF00D68F), size: 20),
                    SizedBox(width: 10),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Select Asset to Receive',
                            style: TextStyle(
                              color: Colors.white,
                              fontSize: 14,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          SizedBox(height: 2),
                          Text(
                            'Single-Coin Locked Mode prevents cross-network deposit mistakes.',
                            style: TextStyle(
                              color: Color(0xFF9CA3AF),
                              fontSize: 11.5,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 14),
              ...assets.map((asset) {
                final addr = _activeAddress(asset);
                final preview = addr.length > 16
                    ? '${addr.substring(0, 8)}...${addr.substring(addr.length - 6)}'
                    : addr;
                return Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: Material(
                    color: const Color(0xFF13151C),
                    borderRadius: BorderRadius.circular(16),
                    child: InkWell(
                      key: ValueKey('receive-select-${asset.code}'),
                      borderRadius: BorderRadius.circular(16),
                      onTap: () => _lockAsset(asset),
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 14, vertical: 12),
                        decoration: BoxDecoration(
                          borderRadius: BorderRadius.circular(16),
                          border: Border.all(
                              color: Colors.white.withValues(alpha: 0.06)),
                        ),
                        child: Row(
                          children: [
                            CircleAvatar(
                              radius: 17,
                              backgroundColor:
                                  asset.accentColor.withValues(alpha: 0.16),
                              child: Text(
                                asset.symbol,
                                style: TextStyle(
                                  color: asset.accentColor,
                                  fontWeight: FontWeight.w800,
                                  fontSize: 10,
                                ),
                              ),
                            ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    asset.title,
                                    style: const TextStyle(
                                      color: Colors.white,
                                      fontSize: 13.5,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  const SizedBox(height: 2),
                                  Text(
                                    asset.networkLabel,
                                    style: const TextStyle(
                                      color: Color(0xFF9CA3AF),
                                      fontSize: 11,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                            if (preview.isNotEmpty)
                              Text(
                                preview,
                                style: const TextStyle(
                                  color: Color(0xFF6B7280),
                                  fontSize: 10.5,
                                  fontFamily: 'monospace',
                                ),
                              ),
                            const SizedBox(width: 8),
                            const Icon(Icons.lock_rounded,
                                size: 16, color: Color(0xFF00D68F)),
                          ],
                        ),
                      ),
                    ),
                  ),
                );
              }),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final config = NetworkController.instance.config;
    final asset = _lockedAsset;
    if (asset == null) {
      return _buildAssetPicker(config);
    }

    final addr = _activeAddress(asset);
    final pubKey = _activePublicKeyHex(asset);
    final uri = _paymentUri(asset);
    final formatError = (_addrs != null &&
            _verificationError == null &&
            !ReceiveAssetCatalog.isValidAddressForAsset(
              asset,
              ReceiveAssetCatalog.addressFor(asset, _addrs!),
              config,
            ))
        ? 'Address format verification failed for ${asset.title} (${asset.networkLabel}).'
        : null;
    final effectiveError = _verificationError ?? formatError;

    return Align(
      alignment: Alignment.topCenter,
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 36),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Single-Coin Locked Banner (no other coin switcher chips)
              Container(
                key: const ValueKey('receive-locked-badge'),
                padding:
                    const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                decoration: BoxDecoration(
                  color: const Color(0xFF0E221B),
                  borderRadius: BorderRadius.circular(16),
                  border: Border.all(
                      color: const Color(0xFF00D68F).withValues(alpha: 0.45)),
                ),
                child: Row(
                  children: [
                    const Icon(Icons.lock_rounded,
                        color: Color(0xFF00D68F), size: 18),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'SINGLE-COIN LOCKED • ${asset.title.toUpperCase()} (${asset.symbol})',
                            style: const TextStyle(
                              color: Color(0xFF00D68F),
                              fontSize: 11,
                              fontWeight: FontWeight.w800,
                              letterSpacing: 0.4,
                            ),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            asset.networkLabel,
                            style: const TextStyle(
                              color: Colors.white70,
                              fontSize: 11.5,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (!_externallyLocked)
                      TextButton(
                        key: const ValueKey('receive-change-coin-btn'),
                        onPressed: _unlockToPicker,
                        style: TextButton.styleFrom(
                          foregroundColor: const Color(0xFF38BDF8),
                          padding: const EdgeInsets.symmetric(
                              horizontal: 10, vertical: 4),
                          minimumSize: Size.zero,
                          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                        ),
                        child: const Text(
                          'Change',
                          style: TextStyle(
                              fontSize: 12, fontWeight: FontWeight.w700),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(height: 16),

              // Floating Clean QR Card
              Container(
                padding: const EdgeInsets.all(24),
                decoration: BoxDecoration(
                  color: const Color(0xFF13151C),
                  borderRadius: BorderRadius.circular(28),
                  border:
                      Border.all(color: Colors.white.withValues(alpha: 0.06)),
                ),
                child: Column(
                  children: [
                    if (effectiveError != null)
                      Container(
                        padding: const EdgeInsets.all(16),
                        decoration: BoxDecoration(
                          color: const Color(0xFF3B1219),
                          borderRadius: BorderRadius.circular(16),
                          border: Border.all(color: Colors.redAccent),
                        ),
                        child: Column(
                          children: [
                            const Icon(Icons.gpp_bad_outlined,
                                color: Colors.redAccent, size: 36),
                            const SizedBox(height: 10),
                            Text(
                              effectiveError,
                              textAlign: TextAlign.center,
                              style: const TextStyle(
                                color: Colors.redAccent,
                                fontSize: 12.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ],
                        ),
                      )
                    else ...[
                      Container(
                        padding: const EdgeInsets.all(14),
                        decoration: BoxDecoration(
                          color: Colors.white,
                          borderRadius: BorderRadius.circular(20),
                        ),
                        child: uri.isEmpty
                            ? const SizedBox(
                                width: 210,
                                height: 210,
                                child: Center(
                                  child: CircularProgressIndicator(),
                                ),
                              )
                            : Stack(
                                alignment: Alignment.center,
                                children: [
                                  QrImageView(
                                    data: uri,
                                    version: QrVersions.auto,
                                    size: 210,
                                    errorCorrectionLevel: QrErrorCorrectLevel.H,
                                    eyeStyle: const QrEyeStyle(
                                        eyeShape: QrEyeShape.circle,
                                        color: Color(0xFF08090C)),
                                    dataModuleStyle: const QrDataModuleStyle(
                                        dataModuleShape: QrDataModuleShape.circle,
                                        color: Color(0xFF08090C)),
                                  ),
                                  Container(
                                    width: 44,
                                    height: 44,
                                    decoration: BoxDecoration(
                                      shape: BoxShape.circle,
                                      gradient: LinearGradient(colors: [
                                        asset.accentColor,
                                        const Color(0xFF00D68F)
                                      ]),
                                      border: Border.all(
                                          color: Colors.white, width: 3.5),
                                    ),
                                    alignment: Alignment.center,
                                    child: Text(
                                      asset.symbol,
                                      style: const TextStyle(
                                          color: Color(0xFF08090C),
                                          fontWeight: FontWeight.w900,
                                          fontSize: 10),
                                    ),
                                  ),
                                ],
                              ),
                      ),
                    ],
                    const SizedBox(height: 18),
                    Text(
                      'Receive ${asset.symbol}',
                      style: const TextStyle(
                          color: Colors.white,
                          fontSize: 16,
                          fontWeight: FontWeight.w700),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      '${asset.title} • ${asset.networkLabel}',
                      textAlign: TextAlign.center,
                      style: const TextStyle(
                        color: Color(0xFF9CA3AF),
                        fontSize: 11.5,
                        fontWeight: FontWeight.w500,
                      ),
                    ),
                    const SizedBox(height: 10),
                    InkWell(
                      onTap: addr.isEmpty
                          ? null
                          : () => _copyLockedAddress(asset),
                      borderRadius: BorderRadius.circular(14),
                      child: Container(
                        width: double.infinity,
                        padding: const EdgeInsets.symmetric(
                            horizontal: 14, vertical: 12),
                        decoration: BoxDecoration(
                          color: const Color(0xFF08090C),
                          borderRadius: BorderRadius.circular(14),
                          border: Border.all(
                              color: Colors.white.withValues(alpha: 0.06)),
                        ),
                        child: Row(
                          children: [
                            Expanded(
                              child: SelectableText(
                                effectiveError != null
                                    ? 'Address blocked — verification failed'
                                    : (addr.isEmpty ? 'Generating...' : addr),
                                style: TextStyle(
                                    color: effectiveError != null
                                        ? Colors.redAccent
                                        : const Color(0xFFE5E7EB),
                                    fontSize: 11.5,
                                    fontFamily: 'monospace'),
                              ),
                            ),
                            if (addr.isNotEmpty) ...[
                              const SizedBox(width: 8),
                              const Icon(Icons.copy_rounded,
                                  size: 16, color: Colors.white70),
                            ],
                          ],
                        ),
                      ),
                    ),
                    if (pubKey.isNotEmpty) ...[
                      const SizedBox(height: 8),
                      Text(
                        'PubKey: ${pubKey.length > 20 ? '${pubKey.substring(0, 10)}...${pubKey.substring(pubKey.length - 8)}' : pubKey}',
                        style: const TextStyle(
                          color: Color(0xFF6B7280),
                          fontSize: 10.5,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ],
                    const SizedBox(height: 12),
                    SizedBox(
                      width: double.infinity,
                      child: OutlinedButton.icon(
                        key: const ValueKey('receive-copy-address-btn'),
                        onPressed: addr.isEmpty
                            ? null
                            : () => _copyLockedAddress(asset),
                        icon: const Icon(Icons.copy_rounded, size: 16),
                        label: Text(
                          'Copy ${asset.symbol} (${asset.title}) Address',
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                              fontWeight: FontWeight.w700, fontSize: 12.5),
                        ),
                        style: OutlinedButton.styleFrom(
                          foregroundColor: const Color(0xFF00D68F),
                          side: BorderSide(
                              color: const Color(0xFF00D68F)
                                  .withValues(alpha: 0.45)),
                          padding: const EdgeInsets.symmetric(vertical: 12),
                          shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(14)),
                        ),
                      ),
                    ),
                    if (asset.supportsAmountAndMemoUri) ...[
                      const SizedBox(height: 14),
                      Row(
                        children: [
                          Expanded(
                            child: TextField(
                              controller: _amountCtrl,
                              keyboardType:
                                  const TextInputType.numberWithOptions(
                                      decimal: true),
                              onChanged: (_) => setState(() {}),
                              style: const TextStyle(
                                  color: Colors.white, fontSize: 13),
                              decoration: InputDecoration(
                                hintText: 'Amount (optional)',
                                hintStyle: const TextStyle(
                                    color: Color(0xFF6B7280), fontSize: 12),
                                filled: true,
                                fillColor: const Color(0xFF08090C),
                                contentPadding: const EdgeInsets.symmetric(
                                    horizontal: 12, vertical: 12),
                                border: OutlineInputBorder(
                                    borderRadius: BorderRadius.circular(12),
                                    borderSide: BorderSide.none),
                              ),
                            ),
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: TextField(
                              controller: _memoCtrl,
                              onChanged: (_) => setState(() {}),
                              style: const TextStyle(
                                  color: Colors.white, fontSize: 13),
                              decoration: InputDecoration(
                                hintText: 'Note (optional)',
                                hintStyle: const TextStyle(
                                    color: Color(0xFF6B7280), fontSize: 12),
                                filled: true,
                                fillColor: const Color(0xFF08090C),
                                contentPadding: const EdgeInsets.symmetric(
                                    horizontal: 12, vertical: 12),
                                border: OutlineInputBorder(
                                    borderRadius: BorderRadius.circular(12),
                                    borderSide: BorderSide.none),
                              ),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(height: 12),
              Container(
                key: const ValueKey('receive-network-warning'),
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: const Color(0xFF2B1D0A),
                  borderRadius: BorderRadius.circular(14),
                  border: Border.all(
                      color: const Color(0xFFF59E0B).withValues(alpha: 0.4)),
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const Icon(Icons.warning_amber_rounded,
                        color: Color(0xFFFBBF24), size: 18),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        'Only send ${asset.symbol} on ${asset.networkLabel} to this address. Sending any other coin or using another network may result in permanent loss.',
                        style: const TextStyle(
                            color: Color(0xFFFDE68A), fontSize: 11.5),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 10),
              const Text(
                'Balance checks are informational only and do not match a payment to this invoice.',
                textAlign: TextAlign.center,
                style: TextStyle(color: Color(0xFF9CA3AF), fontSize: 11.5),
              ),
              const SizedBox(height: 10),
              ElevatedButton(
                onPressed: _checking ? null : () => _checkOnChainPayment(asset),
                style: ElevatedButton.styleFrom(
                  backgroundColor: Colors.white,
                  foregroundColor: const Color(0xFF08090C),
                  padding: const EdgeInsets.symmetric(vertical: 15),
                  shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(16)),
                ),
                child: _checking
                    ? const SizedBox(
                        width: 18,
                        height: 18,
                        child: CircularProgressIndicator(
                            strokeWidth: 2, color: Color(0xFF08090C)))
                    : const Text('View Balance Only',
                        style: TextStyle(
                            fontWeight: FontWeight.w700, fontSize: 14)),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
