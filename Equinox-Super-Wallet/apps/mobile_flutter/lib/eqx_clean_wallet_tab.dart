import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'eqx_clean_merchant_tab.dart';
import 'eqx_easy_pay_sheet.dart';
import 'eqx_gasless_usdc_sheet.dart';
import 'eqx_multichain_vault.dart';
import 'eqx_pos_pay_any_coin.dart';
import 'eqx_v2_rpc_sheet.dart';
import 'screens/auto_earn_screen.dart';
import 'screens/crypto_sip_screen.dart';
import 'screens/rewards_screen.dart';
import 'screens/scam_shield_screen.dart';
import 'services/equinox_rpc_service.dart';
import 'services/network_controller.dart';
import 'services/theme_controller.dart';
import 'widgets/buy_crypto_sheet.dart';
import 'widgets/network_switcher_pill.dart';
import 'widgets/spend_gift_cards_sheet.dart';

class EqxCleanWalletTab extends StatefulWidget {
  const EqxCleanWalletTab({super.key});

  @override
  State<EqxCleanWalletTab> createState() => _EqxCleanWalletTabState();
}

class _EqxCleanWalletTabState extends State<EqxCleanWalletTab> {
  bool _loading = true;
  bool _hideBalance = false;
  bool _claimingFaucet = false;
  MultiChainAddresses? _addrs;
  List<ChainBalance> _balances = [];
  Set<String> _visibleAssetIds = {};

  @override
  void initState() {
    super.initState();
    NetworkController.instance.addListener(_onNetworkChanged);
    if (NetworkController.instance.backgroundPollingEnabled) {
      _loadRealVault();
    } else {
      _loading = false;
    }
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    // Immediately clear cached balances, UTXOs, and tx history on switch.
    final shouldPoll = NetworkController.instance.backgroundPollingEnabled;
    setState(() {
      _addrs = null;
      _balances = [];
      _loading = shouldPoll;
    });
    NetworkController.instance.clearSessionCaches();
    PosTransactionHistory.clear();
    if (shouldPoll) {
      _loadRealVault();
    }
  }

  Future<void> _loadRealVault() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    setState(() => _loading = true);
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      final list = await EqxMultiChainVault.fetchAllBalances(
        addrs,
        networkConfig: config,
      );
      final savedVisibleAssetIds =
          await EqxMultiChainVault.loadVisibleAssetIds();
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _addrs = addrs;
        _balances = list;
        _visibleAssetIds = {
          ...(savedVisibleAssetIds ??
              list.map((balance) => balance.assetId).toSet()),
          ...list
              .where((balance) => balance.symbol == config.symbol)
              .map((balance) => balance.assetId),
        };
        _loading = false;
      });
    } catch (_) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _loading = false);
      }
    }
  }

  Future<void> _claimTestnetFaucet() async {
    final config = NetworkController.instance.config;
    if (!config.faucetEnabled) return;
    final address = _addrs?.eqxAddress ?? '';
    if (address.isEmpty) return;

    setState(() => _claimingFaucet = true);
    try {
      await EquinoxRpcService(networkConfig: config)
          .requestTestnetFaucet(recipientAddress: address);
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Testnet ${config.symbol} faucet request submitted!'),
          backgroundColor: const Color(0xFF059669),
        ),
      );
      await _loadRealVault();
    } catch (e) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Faucet request failed: $e'),
          backgroundColor: const Color(0xFFEF4444),
        ),
      );
    } finally {
      if (mounted) setState(() => _claimingFaucet = false);
    }
  }

  void _copy(String label, String value) {
    Clipboard.setData(ClipboardData(text: value));
    HapticFeedback.lightImpact();
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text('$label copied',
            style: const TextStyle(
                color: Colors.white, fontWeight: FontWeight.w600)),
        behavior: SnackBarBehavior.floating,
        backgroundColor: const Color(0xFF1F2430),
      ),
    );
  }

  Future<void> _saveVisibleAssetIds(Set<String> assetIds) async {
    await EqxMultiChainVault.saveVisibleAssetIds(assetIds);
    if (!mounted) return;
    setState(() => _visibleAssetIds = Set<String>.from(assetIds));
  }

  void _openManageCrypto() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _ManageCryptoSheet(
        assets: _balances,
        visibleAssetIds: _visibleAssetIds,
        onVisibilityChanged: _saveVisibleAssetIds,
      ),
    );
  }

  Color _coinColor(String sym) {
    switch (sym) {
      case 'EQX':
        return const Color(0xFFF5B731);
      case 'BTC':
        return const Color(0xFFF7931A);
      case 'ETH':
        return const Color(0xFF627EEA);
      case 'BNB':
        return const Color(0xFFF3BA2F);
      case 'POL':
        return const Color(0xFF8247E5);
      case 'AVAX':
        return const Color(0xFFE84142);
      case 'TRX':
        return const Color(0xFFEF0027);
      case 'SOL':
        return const Color(0xFF14F195);
      case 'USDT':
        return const Color(0xFF26A17B);
      default:
        return const Color(0xFF10B981);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    final netConfig = NetworkController.instance.config;
    final netColor = NetworkColors.forNetwork(netConfig.network);
    final visibleBalances = _balances
        .where((balance) => _visibleAssetIds.contains(balance.assetId))
        .toList();
    final eqxBal = _balances
            .where((b) => b.symbol == netConfig.symbol || b.symbol == 'EQX')
            .firstOrNull
            ?.balance ??
        '—';
    final eqxAddr = _addrs?.eqxAddress ?? '';
    final shortAddr = eqxAddr.length > 14
        ? '${eqxAddr.substring(0, 6)}...${eqxAddr.substring(eqxAddr.length - 4)}'
        : 'Syncing...';

    return RefreshIndicator(
      color: theme.colorScheme.primary,
      backgroundColor: palette.surface,
      onRefresh: _loadRealVault,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 680),
          child: ListView(
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 32),
            children: [
              const TestnetModeBanner(),
              if (netConfig.isTestnet) const SizedBox(height: 10),
              ClipRRect(
                borderRadius: BorderRadius.circular(16),
                child: Container(
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.topLeft,
                      end: Alignment.bottomRight,
                      colors: [palette.surface, palette.raisedSurface],
                    ),
                    borderRadius: BorderRadius.circular(16),
                    border: Border.all(color: palette.border),
                  ),
                  child: Stack(
                    children: [
                      Positioned(
                        top: -105,
                        left: -75,
                        child: Container(
                          width: 220,
                          height: 190,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            gradient: RadialGradient(
                              colors: [
                                palette.primary.withValues(alpha: 0.24),
                                Colors.transparent,
                              ],
                            ),
                          ),
                        ),
                      ),
                      Positioned(
                        top: -115,
                        right: -78,
                        child: Container(
                          width: 220,
                          height: 190,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            gradient: RadialGradient(
                              colors: [
                                palette.accent.withValues(alpha: 0.12),
                                Colors.transparent,
                              ],
                            ),
                          ),
                        ),
                      ),
                      Padding(
                        padding: const EdgeInsets.all(16),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Row(
                              children: [
                                Expanded(
                                  child: Row(
                                    children: [
                                      Flexible(
                                        child: Text(
                                          '${netConfig.symbol} Balance',
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: const TextStyle(
                                            color: Color(0xFFA8B2C2),
                                            fontSize: 13,
                                            fontWeight: FontWeight.w600,
                                            letterSpacing: 0.2,
                                          ),
                                        ),
                                      ),
                                      const SizedBox(width: 8),
                                      GestureDetector(
                                        onTap: () => setState(
                                          () => _hideBalance = !_hideBalance,
                                        ),
                                        child: Icon(
                                          _hideBalance
                                              ? Icons.visibility_off_outlined
                                              : Icons.visibility_outlined,
                                          color: const Color(0xFFA8B2C2),
                                          size: 16,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                                const NetworkSwitcherPill(compact: true),
                                const SizedBox(width: 6),
                                _ShieldSafePill(
                                  onTap: () => Navigator.of(context).push(
                                    MaterialPageRoute<void>(
                                      builder: (_) => const ScamShieldScreen(),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            const SizedBox(height: 8),
                            Row(
                              mainAxisAlignment: MainAxisAlignment.spaceBetween,
                              children: [
                                InkWell(
                                  onTap: () {
                                    showModalBottomSheet<void>(
                                      context: context,
                                      isScrollControlled: true,
                                      backgroundColor: const Color(0xFF0D1117),
                                      shape: const RoundedRectangleBorder(
                                        borderRadius: BorderRadius.vertical(
                                          top: Radius.circular(20),
                                        ),
                                      ),
                                      builder: (_) => EqxV2UtilitySheet(
                                        initialEndpoint: netConfig.rpcUrl,
                                        initialTab: 2,
                                      ),
                                    );
                                  },
                                  borderRadius: BorderRadius.circular(14),
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 8,
                                      vertical: 4,
                                    ),
                                    decoration: BoxDecoration(
                                      color: netColor.withValues(alpha: 0.1),
                                      borderRadius: BorderRadius.circular(14),
                                      border: Border.all(
                                        color: netColor.withValues(alpha: 0.35),
                                      ),
                                    ),
                                    child: Text(
                                      'Chain ${netConfig.chainId} • RPC :${netConfig.rpcPort}',
                                      style: TextStyle(
                                        color: netColor,
                                        fontSize: 10,
                                        fontWeight: FontWeight.w700,
                                      ),
                                    ),
                                  ),
                                ),
                                if (eqxAddr.isNotEmpty)
                                  InkWell(
                                    onTap: () => _copy(
                                      '${netConfig.symbol} Address',
                                      eqxAddr,
                                    ),
                                    borderRadius: BorderRadius.circular(20),
                                    child: Container(
                                      padding: const EdgeInsets.symmetric(
                                        horizontal: 10,
                                        vertical: 5,
                                      ),
                                      decoration: BoxDecoration(
                                        color: palette.background
                                            .withValues(alpha: 0.6),
                                        borderRadius: BorderRadius.circular(20),
                                        border:
                                            Border.all(color: Colors.white10),
                                      ),
                                      child: Row(
                                        mainAxisSize: MainAxisSize.min,
                                        children: [
                                          Text(
                                            shortAddr,
                                            style: const TextStyle(
                                              color: Color(0xFFC1CAD6),
                                              fontSize: 11,
                                              fontFamily: 'monospace',
                                            ),
                                          ),
                                          const SizedBox(width: 5),
                                          const Icon(
                                            Icons.copy_rounded,
                                            size: 12,
                                            color: Color(0xFFC1CAD6),
                                          ),
                                        ],
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                            const SizedBox(height: 10),
                            SizedBox(
                              width: double.infinity,
                              child: FittedBox(
                                fit: BoxFit.scaleDown,
                                alignment: Alignment.centerLeft,
                                child: Text(
                                  _loading
                                      ? '••••••'
                                      : _hideBalance
                                          ? '•••••• ${netConfig.symbol}'
                                          : '$eqxBal ${netConfig.symbol}',
                                  style: TextStyle(
                                    color: palette.primary,
                                    fontSize: 36,
                                    fontWeight: FontWeight.w700,
                                    letterSpacing: -0.8,
                                    fontFeatures: const [
                                      FontFeature.tabularFigures(),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                            if (netConfig.faucetEnabled) ...[
                              const SizedBox(height: 10),
                              Align(
                                alignment: Alignment.centerLeft,
                                child: OutlinedButton.icon(
                                  key: const ValueKey('wallet-testnet-faucet-btn'),
                                  onPressed: _claimingFaucet
                                      ? null
                                      : _claimTestnetFaucet,
                                  icon: const Icon(
                                    Icons.water_drop_outlined,
                                    size: 14,
                                  ),
                                  label: Text(
                                    _claimingFaucet
                                        ? 'Requesting tEQX...'
                                        : 'Testnet Faucet (Claim tEQX)',
                                    style: const TextStyle(
                                      fontSize: 11,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  style: OutlinedButton.styleFrom(
                                    foregroundColor:
                                        NetworkColors.testnetCyberCyan,
                                    side: const BorderSide(
                                      color: NetworkColors.testnetCyberCyan,
                                    ),
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 12,
                                      vertical: 6,
                                    ),
                                    minimumSize: Size.zero,
                                    tapTargetSize:
                                        MaterialTapTargetSize.shrinkWrap,
                                  ),
                                ),
                              ),
                            ],
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 24),

              // Compact actions remain legible in the extension popup.
              Row(
                children: [
                  _quickAction(
                    icon: Icons.arrow_upward_rounded,
                    label: 'Send',
                    onTap: () {
                      showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => const EqxEasyPaySheet(),
                      );
                    },
                  ),
                  _quickAction(
                    icon: Icons.add_rounded,
                    label: 'Buy',
                    highlight: true,
                    onTap: () {
                      showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => BuyCryptoSheet(
                          walletAddress: _addrs?.evmAddress ?? '',
                        ),
                      );
                    },
                  ),
                  _quickAction(
                    icon: Icons.arrow_downward_rounded,
                    label: 'Receive',
                    onTap: () {
                      showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: const Color(0xFF08090C),
                        shape: const RoundedRectangleBorder(
                          borderRadius:
                              BorderRadius.vertical(top: Radius.circular(26)),
                        ),
                        builder: (ctx) => SizedBox(
                          height: MediaQuery.of(ctx).size.height * 0.85,
                          child: Column(
                            children: [
                              const SizedBox(height: 10),
                              Container(
                                width: 42,
                                height: 4,
                                decoration: BoxDecoration(
                                    color: Colors.white24,
                                    borderRadius: BorderRadius.circular(4)),
                              ),
                              const Expanded(child: EqxCleanMerchantTab()),
                            ],
                          ),
                        ),
                      );
                    },
                  ),
                  _quickAction(
                    icon: Icons.shopping_cart_rounded,
                    label: 'Pay',
                    accent: const Color(0xFFF5B731),
                    onTap: () {
                      showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => const EqxPosPayEntrySheet(),
                      );
                    },
                  ),
                  _quickAction(
                    icon: Icons.bolt_rounded,
                    label: 'Gasless',
                    accent: const Color(0xFF38BDF8),
                    onTap: () {
                      showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => const EqxGaslessUsdcSheet(),
                      );
                    },
                  ),
                ],
              ),
              const SizedBox(height: 16),

              SizedBox(
                height: 94,
                child: ListView(
                  scrollDirection: Axis.horizontal,
                  children: [
                    _SuperAppHighlightCard(
                      icon: Icons.savings_outlined,
                      title: 'Auto-Earn',
                      subtitle: '6% APY',
                      accent: Color(0xFF7C3AED),
                      onTap: () => Navigator.of(context).push(
                        MaterialPageRoute<void>(
                          builder: (_) => const AutoEarnScreen(),
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    _SuperAppHighlightCard(
                      icon: Icons.autorenew_rounded,
                      title: 'Crypto SIP',
                      subtitle: 'Invest on a schedule',
                      accent: Color(0xFF7C3AED),
                      onTap: () => Navigator.of(context).push(
                        MaterialPageRoute<void>(
                          builder: (_) => const CryptoSipScreen(),
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    _SuperAppHighlightCard(
                      icon: Icons.card_giftcard_rounded,
                      title: 'Spend',
                      subtitle: 'Gift Cards',
                      accent: const Color(0xFF7C3AED),
                      onTap: () => showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => const SpendGiftCardsSheet(),
                      ),
                    ),
                    const SizedBox(width: 10),
                    _SuperAppHighlightCard(
                      icon: Icons.casino_outlined,
                      title: 'Daily Spin',
                      subtitle: '& Rewards',
                      accent: Color(0xFF7C3AED),
                      onTap: () => Navigator.of(context).push(
                        MaterialPageRoute<void>(
                          builder: (_) => const RewardsScreen(),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 20),

              // Section Header
              const Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(
                    'Crypto',
                    style: TextStyle(
                        color: Colors.white,
                        fontSize: 16,
                        fontWeight: FontWeight.w700),
                  ),
                  Text(
                    'Networks',
                    style: TextStyle(color: Color(0xFF6B7280), fontSize: 12),
                  ),
                ],
              ),
              const SizedBox(height: 12),

              // Clean Minimalist Asset List
              if (_loading)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 48),
                  child: Center(
                      child: CircularProgressIndicator(
                          color: theme.colorScheme.primary, strokeWidth: 2.5)),
                )
              else
                Container(
                  decoration: BoxDecoration(
                    color: palette.surface,
                    borderRadius: BorderRadius.circular(20),
                    border: Border.all(color: palette.border),
                  ),
                  child: Column(
                    children: visibleBalances.isEmpty
                        ? const [
                            Padding(
                              padding: EdgeInsets.all(20),
                              child: Text(
                                'No assets selected. Manage Crypto to show assets.',
                                textAlign: TextAlign.center,
                                style: TextStyle(color: Color(0xFF9CA3AF)),
                              ),
                            ),
                          ]
                        : List.generate(visibleBalances.length, (i) {
                            final item = visibleBalances[i];
                            final isLast = i == visibleBalances.length - 1;
                            final col = _coinColor(item.symbol);
                            return Column(
                              children: [
                                InkWell(
                                  onTap: item.address.isEmpty
                                      ? null
                                      : () => _copy(
                                            '${item.symbol} Address',
                                            item.address,
                                          ),
                                  borderRadius: BorderRadius.circular(20),
                                  child: Padding(
                                    padding: const EdgeInsets.symmetric(
                                        horizontal: 16, vertical: 15),
                                    child: Row(
                                      children: [
                                        Container(
                                          width: 40,
                                          height: 40,
                                          decoration: BoxDecoration(
                                            color: col.withValues(alpha: 0.14),
                                            shape: BoxShape.circle,
                                          ),
                                          alignment: Alignment.center,
                                          child: Text(
                                            item.symbol,
                                            style: TextStyle(
                                                color: col,
                                                fontSize: 11,
                                                fontWeight: FontWeight.w800),
                                          ),
                                        ),
                                        const SizedBox(width: 14),
                                        Expanded(
                                          child: Column(
                                            crossAxisAlignment:
                                                CrossAxisAlignment.start,
                                            children: [
                                              Text(
                                                item.chainName,
                                                style: const TextStyle(
                                                    color: Colors.white,
                                                    fontSize: 14,
                                                    fontWeight:
                                                        FontWeight.w600),
                                              ),
                                              const SizedBox(height: 3),
                                              Text(
                                                item.status,
                                                style: const TextStyle(
                                                    color: Color(0xFF6B7280),
                                                    fontSize: 11),
                                              ),
                                            ],
                                          ),
                                        ),
                                        Column(
                                          crossAxisAlignment:
                                              CrossAxisAlignment.end,
                                          children: [
                                            Text(
                                              _hideBalance
                                                  ? '••••'
                                                  : '${item.balance} ${item.symbol}',
                                              style: const TextStyle(
                                                  color: Colors.white,
                                                  fontSize: 14,
                                                  fontWeight: FontWeight.w600,
                                                  fontFeatures: [
                                                    FontFeature
                                                        .tabularFigures(),
                                                  ]),
                                            ),
                                            const SizedBox(height: 3),
                                            Text(
                                              item.address.isEmpty
                                                  ? 'Not configured'
                                                  : 'Tap to copy',
                                              style: const TextStyle(
                                                  color: Color(0xFF6B7280),
                                                  fontSize: 10),
                                            ),
                                          ],
                                        ),
                                      ],
                                    ),
                                  ),
                                ),
                                if (!isLast)
                                  Divider(
                                      height: 1,
                                      indent: 70,
                                      endIndent: 16,
                                      color:
                                          Colors.white.withValues(alpha: 0.05)),
                              ],
                            );
                          }),
                  ),
                ),
              const SizedBox(height: 12),
              SizedBox(
                width: double.infinity,
                child: OutlinedButton.icon(
                  onPressed: _openManageCrypto,
                  icon: const Icon(Icons.add_rounded, size: 18),
                  label: const Text(
                    'Manage Crypto',
                    style: TextStyle(fontWeight: FontWeight.w700),
                  ),
                  style: OutlinedButton.styleFrom(
                    foregroundColor: theme.colorScheme.primary,
                    backgroundColor: palette.background,
                    side: BorderSide(color: theme.colorScheme.primary),
                    padding: const EdgeInsets.symmetric(vertical: 14),
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(14),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _quickAction({
    required IconData icon,
    required String label,
    VoidCallback? onTap,
    bool highlight = false,
    Color? accent,
  }) {
    final theme = Theme.of(context);
    final bg = highlight ? theme.colorScheme.primary : theme.cardColor;
    final fg =
        highlight ? theme.colorScheme.onPrimary : (accent ?? Colors.white);
    return Expanded(
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 2),
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(18),
          child: Container(
            padding: const EdgeInsets.symmetric(vertical: 11),
            decoration: BoxDecoration(
              color: highlight ? null : bg,
              gradient: highlight
                  ? LinearGradient(
                      colors: [
                        theme.colorScheme.primary,
                        theme.colorScheme.secondary,
                      ],
                    )
                  : null,
              borderRadius: BorderRadius.circular(18),
              border: highlight ? null : Border.all(color: Colors.white10),
            ),
            child: Column(
              children: [
                Icon(icon, color: fg, size: 20),
                const SizedBox(height: 4),
                Text(
                  label,
                  style: TextStyle(
                    color: highlight
                        ? theme.colorScheme.onPrimary
                        : const Color(0xFFD1D5DB),
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _ShieldSafePill extends StatelessWidget {
  const _ShieldSafePill({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Semantics(
      button: true,
      label: 'Scam Shield: demo only; no safety check performed',
      child: Material(
        color: Colors.transparent,
        borderRadius: BorderRadius.circular(20),
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(20),
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 6),
            decoration: BoxDecoration(
              color: const Color(0xFFFBBF24).withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(20),
              border: Border.all(
                color: const Color(0xFFFBBF24).withValues(alpha: 0.38),
              ),
            ),
            child: const Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.info_outline_rounded,
                    color: Color(0xFFFBBF24), size: 14),
                SizedBox(width: 5),
                Text(
                  'Shield: Demo',
                  style: TextStyle(
                    color: Color(0xFFFBBF24),
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SuperAppHighlightCard extends StatelessWidget {
  final IconData icon;
  final String title;
  final String subtitle;
  final Color accent;
  final VoidCallback? onTap;

  const _SuperAppHighlightCard({
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.accent,
    this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(16),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(16),
        child: Ink(
          width: 158,
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
          decoration: BoxDecoration(
            color: const Color(0xFF0B0F14),
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: accent.withValues(alpha: 0.22)),
          ),
          child: Row(
            children: [
              Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: accent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(11),
                ),
                child: Icon(icon, color: accent, size: 19),
              ),
              const SizedBox(width: 9),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 12,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Color(0xFF9CA3AF),
                        fontSize: 10,
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ManageCryptoSheet extends StatefulWidget {
  const _ManageCryptoSheet({
    required this.assets,
    required this.visibleAssetIds,
    required this.onVisibilityChanged,
  });

  final List<ChainBalance> assets;
  final Set<String> visibleAssetIds;
  final Future<void> Function(Set<String>) onVisibilityChanged;

  @override
  State<_ManageCryptoSheet> createState() => _ManageCryptoSheetState();
}

class _ManageCryptoSheetState extends State<_ManageCryptoSheet> {
  final _searchController = TextEditingController();
  late Set<String> _visibleAssetIds;
  String? _savingAssetId;

  @override
  void initState() {
    super.initState();
    _visibleAssetIds = Set<String>.from(widget.visibleAssetIds);
  }

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  Future<void> _setAssetVisibility(ChainBalance asset, bool isVisible) async {
    final updatedIds = Set<String>.from(_visibleAssetIds);
    if (isVisible) {
      updatedIds.add(asset.assetId);
    } else {
      updatedIds.remove(asset.assetId);
    }

    setState(() => _savingAssetId = asset.assetId);
    try {
      await widget.onVisibilityChanged(updatedIds);
      if (!mounted) return;
      setState(() => _visibleAssetIds = updatedIds);
    } catch (error) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Could not save crypto preferences: $error'),
          backgroundColor: const Color(0xFFEF4444),
        ),
      );
    } finally {
      if (mounted) setState(() => _savingAssetId = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    final query = _searchController.text.trim().toLowerCase();
    final filteredAssets = widget.assets.where((asset) {
      return query.isEmpty ||
          asset.chainName.toLowerCase().contains(query) ||
          asset.symbol.toLowerCase().contains(query);
    }).toList();

    return Container(
      height: MediaQuery.of(context).size.height * 0.78,
      decoration: BoxDecoration(
        color: const Color(0xFF070A10),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        border: Border.all(color: Colors.white12),
      ),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            18,
            12,
            18,
            MediaQuery.of(context).viewInsets.bottom + 16,
          ),
          child: Column(
            children: [
              Container(
                width: 40,
                height: 4,
                decoration: BoxDecoration(
                  color: Colors.white24,
                  borderRadius: BorderRadius.circular(4),
                ),
              ),
              const SizedBox(height: 18),
              Row(
                children: [
                  const Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Manage Crypto',
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: 18,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        SizedBox(height: 4),
                        Text(
                          'Choose which assets appear in your wallet',
                          style: TextStyle(
                            color: Color(0xFF9CA3AF),
                            fontSize: 12,
                          ),
                        ),
                      ],
                    ),
                  ),
                  IconButton(
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close, color: Colors.white70),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              TextField(
                controller: _searchController,
                onChanged: (_) => setState(() {}),
                style: const TextStyle(color: Colors.white),
                decoration: InputDecoration(
                  hintText: 'Search coins or networks',
                  hintStyle: const TextStyle(color: Color(0xFF6B7280)),
                  prefixIcon:
                      const Icon(Icons.search, color: Color(0xFF9CA3AF)),
                  suffixIcon: _searchController.text.isEmpty
                      ? null
                      : IconButton(
                          onPressed: () {
                            _searchController.clear();
                            setState(() {});
                          },
                          icon:
                              const Icon(Icons.close, color: Color(0xFF9CA3AF)),
                        ),
                  filled: true,
                  fillColor: const Color(0xFF131A2A),
                  border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(14),
                    borderSide: BorderSide.none,
                  ),
                  contentPadding: const EdgeInsets.symmetric(vertical: 12),
                ),
              ),
              const SizedBox(height: 10),
              Expanded(
                child: filteredAssets.isEmpty
                    ? const Center(
                        child: Text(
                          'No matching assets',
                          style: TextStyle(color: Color(0xFF9CA3AF)),
                        ),
                      )
                    : ListView.separated(
                        itemCount: filteredAssets.length,
                        separatorBuilder: (_, __) => Divider(
                          height: 1,
                          color: Colors.white.withValues(alpha: 0.06),
                        ),
                        itemBuilder: (context, index) {
                          final asset = filteredAssets[index];
                          return ListTile(
                            contentPadding:
                                const EdgeInsets.symmetric(horizontal: 2),
                            title: Text(
                              asset.chainName,
                              style: const TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.w600,
                                fontSize: 14,
                              ),
                            ),
                            subtitle: Text(
                              '${asset.symbol} · ${asset.status}',
                              style: const TextStyle(
                                color: Color(0xFF9CA3AF),
                                fontSize: 11,
                              ),
                            ),
                            trailing: Switch.adaptive(
                              value: _visibleAssetIds.contains(asset.assetId),
                              onChanged: _savingAssetId != null
                                  ? null
                                  : (value) =>
                                      _setAssetVisibility(asset, value),
                              activeTrackColor: const Color(0xFF10B981),
                            ),
                          );
                        },
                      ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
