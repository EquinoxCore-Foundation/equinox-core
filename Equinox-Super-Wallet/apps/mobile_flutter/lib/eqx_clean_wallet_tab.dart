import 'dart:convert';
import 'dart:math';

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
import 'services/market_feed_service.dart';
import 'services/network_controller.dart';
import 'services/theme_controller.dart';
import 'widgets/buy_crypto_sheet.dart';
import 'widgets/network_switcher_pill.dart';
import 'widgets/pro_candlestick_chart.dart';
import 'widgets/spend_gift_cards_sheet.dart';

class _MarketSpot {
  final String symbol;
  final String pair;
  final double price;
  final double changePct;
  final List<double> sparkline;

  const _MarketSpot({
    required this.symbol,
    required this.pair,
    required this.price,
    required this.changePct,
    required this.sparkline,
  });
}

class EqxCleanWalletTab extends StatefulWidget {
  const EqxCleanWalletTab({super.key});

  @override
  State<EqxCleanWalletTab> createState() => _EqxCleanWalletTabState();
}

class _EqxCleanWalletTabState extends State<EqxCleanWalletTab> {
  static const _featuredSymbols = [
    'BTCUSDT',
    'ETHUSDT',
    'SOLUSDT',
    'BNBUSDT',
    'AVAXUSDT',
    'LINKUSDT',
  ];

  bool _loading = true;
  bool _hideBalance = false;
  bool _claimingFaucet = false;
  bool _opIsBuy = true;
  String _chartSymbol = 'BTC';
  String _opAsset = 'BTC';
  final TextEditingController _opAmountCtrl = TextEditingController(text: '250');

  MultiChainAddresses? _addrs;
  List<ChainBalance> _balances = [];
  Set<String> _visibleAssetIds = {};
  List<_MarketSpot> _spots = const [
    _MarketSpot(
      symbol: 'BTC',
      pair: 'BTC/USDT',
      price: 0,
      changePct: 0,
      sparkline: [1.0, 1.02, 0.99, 1.04, 1.03, 1.07, 1.06, 1.09],
    ),
    _MarketSpot(
      symbol: 'ETH',
      pair: 'ETH/USDT',
      price: 0,
      changePct: 0,
      sparkline: [1.0, 0.98, 1.01, 1.03, 1.02, 1.05, 1.04, 1.06],
    ),
    _MarketSpot(
      symbol: 'SOL',
      pair: 'SOL/USDT',
      price: 0,
      changePct: 0,
      sparkline: [1.0, 1.03, 1.01, 0.99, 1.02, 1.06, 1.08, 1.10],
    ),
  ];

  @override
  void initState() {
    super.initState();
    NetworkController.instance.addListener(_onNetworkChanged);
    if (NetworkController.instance.backgroundPollingEnabled) {
      _loadRealVault();
      _loadMarketSpots();
    } else {
      _loading = false;
    }
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _opAmountCtrl.dispose();
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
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

  _MarketSpot _buildSpot(
    String sym,
    double open,
    double high,
    double low,
    double last,
    double pct,
  ) {
    final mid = (open + last) / 2;
    return _MarketSpot(
      symbol: sym,
      pair: '$sym/USDT',
      price: last,
      changePct: pct,
      sparkline: <double>[
        open,
        (open + low) / 2,
        pct >= 0 ? low : high,
        mid,
        (mid + (pct >= 0 ? high : low)) / 2,
        pct >= 0 ? high : low,
        (last + mid) / 2,
        last,
      ],
    );
  }

  Future<void> _loadMarketSpots() async {
    try {
      // 1. Binance public data mirrors (properly URL-encoded)
      final data = await MarketFeedService.getBinanceJson(
        '/api/v3/ticker/24hr',
        {'symbols': jsonEncode(_featuredSymbols)},
      );
      if (data is List<dynamic> && data.isNotEmpty) {
        final parsed = data.map((raw) {
          final m = raw as Map<String, dynamic>;
          final sym = m['symbol'].toString().replaceAll('USDT', '');
          final open = double.tryParse(m['openPrice'].toString()) ?? 1;
          final high = double.tryParse(m['highPrice'].toString()) ?? open;
          final low = double.tryParse(m['lowPrice'].toString()) ?? open;
          final last = double.tryParse(m['lastPrice'].toString()) ?? open;
          final pct = double.tryParse(m['priceChangePercent'].toString()) ?? 0;
          return _buildSpot(sym, open, high, low, last, pct);
        }).toList();
        if (mounted && parsed.isNotEmpty) {
          setState(() => _spots = parsed);
          return;
        }
      }

      // 2. Fallback to Coinbase Exchange 24h stats
      const cbCoins = ['BTC', 'ETH', 'SOL', 'AVAX', 'LINK'];
      final results = await Future.wait(
        cbCoins.map((sym) async {
          final stats = await MarketFeedService.getCoinbaseJson(
            '/products/$sym-USD/stats',
          );
          if (stats is Map<String, dynamic>) {
            final open = double.tryParse(stats['open'].toString()) ?? 0;
            final high = double.tryParse(stats['high'].toString()) ?? open;
            final low = double.tryParse(stats['low'].toString()) ?? open;
            final last = double.tryParse(stats['last'].toString()) ?? open;
            if (last > 0) {
              final pct = open > 0 ? ((last - open) / open) * 100 : 0.0;
              return _buildSpot(sym, open > 0 ? open : last, high, low, last, pct);
            }
          }
          return null;
        }),
      );
      final parsed = results.whereType<_MarketSpot>().toList();
      if (mounted && parsed.isNotEmpty) {
        setState(() => _spots = parsed);
      }
    } catch (_) {
      // Keep graceful offline sparklines if all feeds are unreachable.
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
          backgroundColor: const Color(0xFFF43F5E),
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
        backgroundColor: const Color(0xFF181B22),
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

  void _openSendSheet() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => const EqxEasyPaySheet(),
    );
  }

  void _openBuySheet() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => BuyCryptoSheet(
        walletAddress: _addrs?.evmAddress ?? '',
      ),
    );
  }

  void _openReceiveSheet() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: const Color(0xFF09090B),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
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
                borderRadius: BorderRadius.circular(4),
              ),
            ),
            const Expanded(child: EqxCleanMerchantTab()),
          ],
        ),
      ),
    );
  }

  Color _coinColor(String sym) {
    switch (sym) {
      case 'EQX':
      case 'tEQX':
        return const Color(0xFFF59E0B);
      case 'BTC':
        return const Color(0xFFF7931A);
      case 'ETH':
        return const Color(0xFF627EEA);
      case 'BNB':
        return const Color(0xFFF3BA2F);
      case 'POL':
        return const Color(0xFF8B5CF6);
      case 'AVAX':
        return const Color(0xFFE84142);
      case 'TRX':
        return const Color(0xFFEF0027);
      case 'SOL':
        return const Color(0xFF14F195);
      case 'USDT':
        return const Color(0xFF26A17B);
      case 'LINK':
        return const Color(0xFF3B82F6);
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
        '0.0000';
    final eqxAddr = _addrs?.eqxAddress ?? '';
    final shortAddr = eqxAddr.length > 14
        ? '${eqxAddr.substring(0, 6)}...${eqxAddr.substring(eqxAddr.length - 4)}'
        : 'Syncing...';

    return RefreshIndicator(
      color: theme.colorScheme.primary,
      backgroundColor: palette.surface,
      onRefresh: () async {
        await Future.wait([_loadRealVault(), _loadMarketSpots()]);
      },
      child: LayoutBuilder(
        builder: (context, constraints) {
          final isWide = constraints.maxWidth >= 860;
          if (isWide) {
            return _buildDesktopHybridDashboard(
              palette: palette,
              netConfig: netConfig,
              netColor: netColor,
              visibleBalances: visibleBalances,
              eqxBal: eqxBal,
              eqxAddr: eqxAddr,
              shortAddr: shortAddr,
            );
          }
          return _buildMobileDashboard(
            theme: theme,
            palette: palette,
            netConfig: netConfig,
            netColor: netColor,
            visibleBalances: visibleBalances,
            eqxBal: eqxBal,
            eqxAddr: eqxAddr,
            shortAddr: shortAddr,
          );
        },
      ),
    );
  }

  // Hybrid VeeWallet + Coinbase Desktop Dashboard (>= 860px content width)
  Widget _buildDesktopHybridDashboard({
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
  }) {
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 28),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 1420),
          child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const TestnetModeBanner(),
          if (netConfig.isTestnet) const SizedBox(height: 12),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              // Left Main Column (Balance + 3 Sparklines + Live Chart + Assets)
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _buildHorizonBalanceCard(
                      palette: palette,
                      netConfig: netConfig,
                      netColor: netColor,
                      visibleBalances: visibleBalances,
                      eqxBal: eqxBal,
                      eqxAddr: eqxAddr,
                      shortAddr: shortAddr,
                      isDesktop: true,
                    ),
                    const SizedBox(height: 14),
                    _buildQuickActionsRow(palette),
                    const SizedBox(height: 16),
                    _buildDesktopSparklineRow(palette),
                    const SizedBox(height: 16),
                    // Embedded Live Candlestick Chart (VeeWallet Signature)
                    Container(
                      height: 315,
                      decoration: BoxDecoration(
                        color: const Color(0xFF09090B),
                        borderRadius: BorderRadius.circular(16),
                        border: Border.all(color: palette.border),
                      ),
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(16),
                        child: ProCandlestickChart(
                          key: const ValueKey('dashboard-pro-candlestick-chart'),
                          symbol: _chartSymbol,
                          initialInterval: '15m',
                        ),
                      ),
                    ),
                    const SizedBox(height: 18),
                    _buildAssetsSection(palette, visibleBalances),
                  ],
                ),
              ),
              const SizedBox(width: 18),
              // Right Sidebar Column (Quick Operations + Top Movers + Super-App)
              SizedBox(
                width: 316,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _buildQuickOperationsCard(palette),
                    const SizedBox(height: 14),
                    _buildTopMoversCard(palette),
                    const SizedBox(height: 14),
                    _buildSuperAppGridCard(palette),
                  ],
                ),
              ),
            ],
          ),
        ],
      ),
        ),
      ),
    );
  }

  // Mobile & Extension Popup Dashboard (< 860px)
  Widget _buildMobileDashboard({
    required ThemeData theme,
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
  }) {
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 680),
        child: ListView(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 32),
          children: [
            const TestnetModeBanner(),
            if (netConfig.isTestnet) const SizedBox(height: 10),
            _buildHorizonBalanceCard(
              palette: palette,
              netConfig: netConfig,
              netColor: netColor,
              visibleBalances: visibleBalances,
              eqxBal: eqxBal,
              eqxAddr: eqxAddr,
              shortAddr: shortAddr,
              isDesktop: false,
            ),
            const SizedBox(height: 14),
            _buildQuickActionsRow(palette),
            const SizedBox(height: 14),
            // Horizontal Sparkline Strip
            SizedBox(
              height: 118,
              child: ListView.separated(
                scrollDirection: Axis.horizontal,
                itemCount: min(3, _spots.length),
                separatorBuilder: (_, __) => const SizedBox(width: 10),
                itemBuilder: (context, idx) => SizedBox(
                  width: 162,
                  child: _buildSparklineCard(palette, _spots[idx]),
                ),
              ),
            ),
            const SizedBox(height: 14),
            // Super-App Modules Strip
            SizedBox(
              height: 82,
              child: ListView(
                scrollDirection: Axis.horizontal,
                children: [
                  _SuperAppHighlightCard(
                    palette: palette,
                    icon: Icons.savings_outlined,
                    title: 'Auto-Earn',
                    subtitle: '6% APY Yield',
                    accent: const Color(0xFF10B981),
                    onTap: () => Navigator.of(context).push(
                      MaterialPageRoute<void>(
                        builder: (_) => const AutoEarnScreen(),
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  _SuperAppHighlightCard(
                    palette: palette,
                    icon: Icons.autorenew_rounded,
                    title: 'Crypto SIP',
                    subtitle: 'Scheduled DCA',
                    accent: const Color(0xFF38BDF8),
                    onTap: () => Navigator.of(context).push(
                      MaterialPageRoute<void>(
                        builder: (_) => const CryptoSipScreen(),
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  _SuperAppHighlightCard(
                    palette: palette,
                    icon: Icons.card_giftcard_rounded,
                    title: 'Spend',
                    subtitle: 'Gift Cards',
                    accent: const Color(0xFFF59E0B),
                    onTap: () => showModalBottomSheet<void>(
                      context: context,
                      isScrollControlled: true,
                      backgroundColor: Colors.transparent,
                      builder: (_) => const SpendGiftCardsSheet(),
                    ),
                  ),
                  const SizedBox(width: 10),
                  _SuperAppHighlightCard(
                    palette: palette,
                    icon: Icons.casino_outlined,
                    title: 'Daily Spin',
                    subtitle: '& Rewards',
                    accent: const Color(0xFFA78BFA),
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
            _buildAssetsSection(palette, visibleBalances),
          ],
        ),
      ),
    );
  }

  Widget _buildHorizonBalanceCard({
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
    required bool isDesktop,
  }) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(18),
      child: Container(
        decoration: BoxDecoration(
          color: palette.surface,
          borderRadius: BorderRadius.circular(18),
          border: Border.all(color: palette.border),
        ),
        child: Stack(
          children: [
            // Coinbase-inspired Horizon Glow Backdrop
            Positioned(
              bottom: -115,
              left: 0,
              right: 0,
              child: Center(
                child: Container(
                  width: 340,
                  height: 180,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    gradient: RadialGradient(
                      colors: [
                        const Color(0xFF3B82F6).withValues(alpha: 0.22),
                        palette.primary.withValues(alpha: 0.14),
                        Colors.transparent,
                      ],
                    ),
                  ),
                ),
              ),
            ),
            Padding(
              padding: EdgeInsets.all(isDesktop ? 20 : 16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: double.infinity,
                    child: Wrap(
                      alignment: WrapAlignment.spaceBetween,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: 8,
                      runSpacing: 6,
                      children: [
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Container(
                              width: 7,
                              height: 7,
                              decoration: BoxDecoration(
                                color: netColor,
                                shape: BoxShape.circle,
                              ),
                            ),
                            const SizedBox(width: 7),
                            Text(
                              '${netConfig.symbol} Balance',
                              style: const TextStyle(
                                color: Color(0xFFA1A1AA),
                                fontSize: 12.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                            const SizedBox(width: 6),
                            GestureDetector(
                              onTap: () =>
                                  setState(() => _hideBalance = !_hideBalance),
                              child: Icon(
                                _hideBalance
                                    ? Icons.visibility_off_outlined
                                    : Icons.visibility_outlined,
                                color: const Color(0xFF71717A),
                                size: 16,
                              ),
                            ),
                          ],
                        ),
                        Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            if (!isDesktop)
                              const NetworkSwitcherPill(compact: true),
                            _ShieldSafePill(
                              onTap: () => Navigator.of(context).push(
                                MaterialPageRoute<void>(
                                  builder: (_) => const ScamShieldScreen(),
                                ),
                              ),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      Expanded(
                        child: FittedBox(
                          fit: BoxFit.scaleDown,
                          alignment: Alignment.centerLeft,
                          child: Row(
                            crossAxisAlignment: CrossAxisAlignment.baseline,
                            textBaseline: TextBaseline.alphabetic,
                            children: [
                              Text(
                                _loading
                                    ? '••••••'
                                    : _hideBalance
                                        ? '••••••'
                                        : eqxBal,
                                style: const TextStyle(
                                  color: Colors.white,
                                  fontSize: 36,
                                  fontWeight: FontWeight.w700,
                                  letterSpacing: -1.0,
                                  fontFamily: 'monospace',
                                  fontFeatures: [FontFeature.tabularFigures()],
                                ),
                              ),
                              const SizedBox(width: 8),
                              Text(
                                netConfig.symbol,
                                style: TextStyle(
                                  color: palette.primary,
                                  fontSize: 16,
                                  fontWeight: FontWeight.w800,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Tooltip(
                        message: 'Receive / Deposit',
                        child: InkWell(
                          onTap: _openReceiveSheet,
                          borderRadius: BorderRadius.circular(20),
                          child: Container(
                            width: 36,
                            height: 36,
                            decoration: BoxDecoration(
                              color: Colors.white,
                              shape: BoxShape.circle,
                              boxShadow: [
                                BoxShadow(
                                  color: Colors.white.withValues(alpha: 0.14),
                                  blurRadius: 10,
                                ),
                              ],
                            ),
                            child: const Icon(Icons.add_rounded,
                                color: Color(0xFF09090B), size: 22),
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      InkWell(
                        onTap: () {
                          showModalBottomSheet<void>(
                            context: context,
                            isScrollControlled: true,
                            backgroundColor: const Color(0xFF09090B),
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
                        borderRadius: BorderRadius.circular(8),
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 9, vertical: 5),
                          decoration: BoxDecoration(
                            color: palette.raisedSurface,
                            borderRadius: BorderRadius.circular(8),
                            border: Border.all(
                                color: netColor.withValues(alpha: 0.35)),
                          ),
                          child: Text(
                            'Chain ${netConfig.chainId} • RPC :${netConfig.rpcPort}',
                            style: TextStyle(
                              color: netColor,
                              fontSize: 10,
                              fontWeight: FontWeight.w700,
                              fontFamily: 'monospace',
                            ),
                          ),
                        ),
                      ),
                      if (eqxAddr.isNotEmpty)
                        InkWell(
                          onTap: () =>
                              _copy('${netConfig.symbol} Address', eqxAddr),
                          borderRadius: BorderRadius.circular(8),
                          child: Container(
                            padding: const EdgeInsets.symmetric(
                                horizontal: 9, vertical: 5),
                            decoration: BoxDecoration(
                              color: palette.raisedSurface,
                              borderRadius: BorderRadius.circular(8),
                              border: Border.all(color: palette.border),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Text(
                                  shortAddr,
                                  style: const TextStyle(
                                    color: Color(0xFFD4D4D8),
                                    fontSize: 10.5,
                                    fontFamily: 'monospace',
                                  ),
                                ),
                                const SizedBox(width: 5),
                                const Icon(Icons.copy_rounded,
                                    size: 12, color: Color(0xFFA1A1AA)),
                              ],
                            ),
                          ),
                        ),
                      if (netConfig.faucetEnabled)
                        OutlinedButton.icon(
                          key: const ValueKey('wallet-testnet-faucet-btn'),
                          onPressed:
                              _claimingFaucet ? null : _claimTestnetFaucet,
                          icon: const Icon(Icons.water_drop_outlined, size: 13),
                          label: Text(
                            _claimingFaucet
                                ? 'Requesting tEQX...'
                                : 'Testnet Faucet (Claim tEQX)',
                            style: const TextStyle(
                              fontSize: 10.5,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          style: OutlinedButton.styleFrom(
                            foregroundColor: NetworkColors.testnetCyberCyan,
                            side: const BorderSide(
                              color: NetworkColors.testnetCyberCyan,
                            ),
                            padding: const EdgeInsets.symmetric(
                                horizontal: 10, vertical: 5),
                            minimumSize: Size.zero,
                            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                          ),
                        ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildQuickActionsRow(ThemePalette palette) {
    return Row(
      children: [
        _quickAction(
          palette: palette,
          icon: Icons.arrow_upward_rounded,
          label: 'Send',
          accent: const Color(0xFFE4E4E7),
          onTap: _openSendSheet,
        ),
        _quickAction(
          palette: palette,
          icon: Icons.add_rounded,
          label: 'Buy',
          highlight: true,
          accent: palette.primary,
          onTap: _openBuySheet,
        ),
        _quickAction(
          palette: palette,
          icon: Icons.arrow_downward_rounded,
          label: 'Receive',
          accent: const Color(0xFF10B981),
          onTap: _openReceiveSheet,
        ),
        _quickAction(
          palette: palette,
          icon: Icons.shopping_cart_outlined,
          label: 'Pay',
          accent: const Color(0xFFF59E0B),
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
          palette: palette,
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
    );
  }

  Widget _buildDesktopSparklineRow(ThemePalette palette) {
    final topThree = _spots.take(3).toList();
    return Row(
      children: [
        for (var i = 0; i < topThree.length; i++) ...[
          Expanded(child: _buildSparklineCard(palette, topThree[i])),
          if (i < topThree.length - 1) const SizedBox(width: 12),
        ],
      ],
    );
  }

  Widget _buildSparklineCard(ThemePalette palette, _MarketSpot spot) {
    final active = _chartSymbol == spot.symbol;
    final up = spot.changePct >= 0;
    final trendCol = up ? const Color(0xFF10B981) : const Color(0xFFF43F5E);
    final coinCol = _coinColor(spot.symbol);

    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(14),
      child: InkWell(
        onTap: () {
          setState(() {
            _chartSymbol = spot.symbol;
            _opAsset = spot.symbol;
          });
          if (MediaQuery.of(context).size.width < 860) {
            showDialog<void>(
              context: context,
              useSafeArea: false,
              builder: (_) => Dialog.fullscreen(
                backgroundColor: const Color(0xFF09090B),
                child: ProCandlestickChart(
                  symbol: spot.symbol,
                  initialInterval: '15m',
                  isFullscreen: true,
                ),
              ),
            );
          }
        },
        borderRadius: BorderRadius.circular(14),
        child: Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(
              color: active
                  ? palette.primary.withValues(alpha: 0.65)
                  : palette.border,
              width: active ? 1.3 : 1,
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Row(
                      children: [
                        Container(
                          width: 24,
                          height: 24,
                          decoration: BoxDecoration(
                            color: coinCol.withValues(alpha: 0.16),
                            borderRadius: BorderRadius.circular(7),
                          ),
                          alignment: Alignment.center,
                          child: Text(
                            spot.symbol.substring(0, min(3, spot.symbol.length)),
                            style: TextStyle(
                              color: coinCol,
                              fontSize: 8.5,
                              fontWeight: FontWeight.w800,
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            spot.pair,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(
                              color: Colors.white,
                              fontSize: 11.5,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 4),
                  Text(
                    '${up ? '▲' : '▼'}${spot.changePct.abs().toStringAsFixed(2)}%',
                    style: TextStyle(
                      color: trendCol,
                      fontSize: 9.5,
                      fontWeight: FontWeight.w700,
                      fontFamily: 'monospace',
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              SizedBox(
                height: 30,
                width: double.infinity,
                child: CustomPaint(
                  painter: _SparklinePainter(
                    points: spot.sparkline,
                    color: trendCol,
                  ),
                ),
              ),
              const SizedBox(height: 6),
              Text(
                spot.price > 0
                    ? '\$${spot.price.toStringAsFixed(spot.price < 10 ? 3 : 2)}'
                    : 'Live Feed',
                style: const TextStyle(
                  color: Color(0xFFD4D4D8),
                  fontSize: 12,
                  fontWeight: FontWeight.w700,
                  fontFamily: 'monospace',
                  fontFeatures: [FontFeature.tabularFigures()],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  // Right Column Card 1: VeeWallet-Style Quick Operations Panel
  Widget _buildQuickOperationsCard(ThemePalette palette) {
    final activeSpot = _spots.where((s) => s.symbol == _opAsset).firstOrNull;
    final price = activeSpot?.price ?? 0;
    final usdAmount = double.tryParse(_opAmountCtrl.text.trim()) ?? 0;
    final estCrypto = (price > 0 && usdAmount > 0) ? (usdAmount / price) : 0.0;

    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const Expanded(
                child: Text(
                  'Operations',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 15,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.all(3),
                decoration: BoxDecoration(
                  color: palette.background,
                  borderRadius: BorderRadius.circular(9),
                  border: Border.all(color: palette.border),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _opModePill(palette, 'Buy', _opIsBuy,
                        () => setState(() => _opIsBuy = true)),
                    _opModePill(palette, 'Send', !_opIsBuy,
                        () => setState(() => _opIsBuy = false)),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          const Text(
            'Amount (USD)',
            style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 11),
          ),
          const SizedBox(height: 6),
          TextField(
            controller: _opAmountCtrl,
            keyboardType: const TextInputType.numberWithOptions(decimal: true),
            onChanged: (_) => setState(() {}),
            style: const TextStyle(
              color: Colors.white,
              fontSize: 14,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
            ),
            decoration: InputDecoration(
              isDense: true,
              prefixText: '\$ ',
              prefixStyle: const TextStyle(color: Color(0xFFA1A1AA)),
              suffixText: 'USD',
              suffixStyle: const TextStyle(
                  color: Color(0xFF71717A),
                  fontSize: 11,
                  fontWeight: FontWeight.w700),
              fillColor: palette.background,
            ),
          ),
          const SizedBox(height: 12),
          const Text(
            'Asset (Estimated)',
            style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 11),
          ),
          const SizedBox(height: 6),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
              color: palette.background,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: palette.border),
            ),
            child: Row(
              children: [
                DropdownButtonHideUnderline(
                  child: DropdownButton<String>(
                    value: _opAsset,
                    dropdownColor: palette.surface,
                    isDense: true,
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                    ),
                    items: ['BTC', 'ETH', 'SOL', 'BNB']
                        .map((s) => DropdownMenuItem(value: s, child: Text(s)))
                        .toList(),
                    onChanged: (v) {
                      if (v != null) {
                        setState(() {
                          _opAsset = v;
                          _chartSymbol = v;
                        });
                      }
                    },
                  ),
                ),
                const Spacer(),
                Text(
                  estCrypto > 0 ? estCrypto.toStringAsFixed(5) : '0.00000',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                    fontFamily: 'monospace',
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 8),
          Text(
            price > 0
                ? '1 $_opAsset ≈ \$${price.toStringAsFixed(price < 10 ? 3 : 2)}'
                : 'Select asset to preview live quote',
            style: const TextStyle(
              color: Color(0xFF71717A),
              fontSize: 10.5,
              fontFamily: 'monospace',
            ),
          ),
          const SizedBox(height: 14),
          FilledButton(
            onPressed: _opIsBuy ? _openBuySheet : _openSendSheet,
            child: Text(
              _opIsBuy ? 'Continue to Buy $_opAsset' : 'Continue to Send',
              style: const TextStyle(fontWeight: FontWeight.w700, fontSize: 13),
            ),
          ),
        ],
      ),
    );
  }

  Widget _opModePill(
    ThemePalette palette,
    String label,
    bool active,
    VoidCallback onTap,
  ) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(7),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
        decoration: BoxDecoration(
          color: active ? palette.raisedSurface : Colors.transparent,
          borderRadius: BorderRadius.circular(7),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: active ? Colors.white : const Color(0xFF71717A),
            fontSize: 11,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  // Right Column Card 2: Coinbase-Style Top Movers
  Widget _buildTopMoversCard(ThemePalette palette) {
    final movers = List<_MarketSpot>.from(_spots)
      ..sort((a, b) => b.changePct.abs().compareTo(a.changePct.abs()));
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(
                'Top Movers',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 14.5,
                  fontWeight: FontWeight.w700,
                ),
              ),
              Text(
                '24h Live',
                style: TextStyle(color: Color(0xFF71717A), fontSize: 11),
              ),
            ],
          ),
          const SizedBox(height: 10),
          for (var i = 0; i < min(5, movers.length); i++) ...[
            _moverRow(palette, movers[i]),
            if (i < min(5, movers.length) - 1)
              Divider(height: 12, color: palette.border),
          ],
        ],
      ),
    );
  }

  Widget _moverRow(ThemePalette palette, _MarketSpot spot) {
    final up = spot.changePct >= 0;
    final col = up ? const Color(0xFF10B981) : const Color(0xFFF43F5E);
    final coinCol = _coinColor(spot.symbol);
    return InkWell(
      onTap: () => setState(() => _chartSymbol = spot.symbol),
      borderRadius: BorderRadius.circular(8),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 3),
        child: Row(
          children: [
            Container(
              width: 30,
              height: 30,
              decoration: BoxDecoration(
                color: coinCol.withValues(alpha: 0.14),
                borderRadius: BorderRadius.circular(8),
              ),
              alignment: Alignment.center,
              child: Text(
                spot.symbol.substring(0, min(3, spot.symbol.length)),
                style: TextStyle(
                  color: coinCol,
                  fontSize: 9,
                  fontWeight: FontWeight.w800,
                ),
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    spot.symbol,
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  Text(
                    spot.pair,
                    style: const TextStyle(
                      color: Color(0xFF71717A),
                      fontSize: 10,
                    ),
                  ),
                ],
              ),
            ),
            Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Text(
                  spot.price > 0
                      ? '\$${spot.price.toStringAsFixed(spot.price < 10 ? 3 : 2)}'
                      : '—',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                    fontFamily: 'monospace',
                  ),
                ),
                Text(
                  '${up ? '+' : ''}${spot.changePct.toStringAsFixed(2)}%',
                  style: TextStyle(
                    color: col,
                    fontSize: 10.5,
                    fontWeight: FontWeight.w700,
                    fontFamily: 'monospace',
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  // Right Column Card 3: 2x2 Super-App Modules
  Widget _buildSuperAppGridCard(ThemePalette palette) {
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text(
            'Explore & Earn',
            style: TextStyle(
              color: Colors.white,
              fontSize: 14,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: _compactModuleTile(
                  palette: palette,
                  icon: Icons.savings_outlined,
                  title: 'Auto-Earn',
                  subtitle: '6% APY',
                  accent: const Color(0xFF10B981),
                  onTap: () => Navigator.of(context).push(
                    MaterialPageRoute<void>(
                      builder: (_) => const AutoEarnScreen(),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: _compactModuleTile(
                  palette: palette,
                  icon: Icons.autorenew_rounded,
                  title: 'Crypto SIP',
                  subtitle: 'DCA Plan',
                  accent: const Color(0xFF38BDF8),
                  onTap: () => Navigator.of(context).push(
                    MaterialPageRoute<void>(
                      builder: (_) => const CryptoSipScreen(),
                    ),
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: _compactModuleTile(
                  palette: palette,
                  icon: Icons.card_giftcard_rounded,
                  title: 'Spend',
                  subtitle: 'Gift Cards',
                  accent: const Color(0xFFF59E0B),
                  onTap: () => showModalBottomSheet<void>(
                    context: context,
                    isScrollControlled: true,
                    backgroundColor: Colors.transparent,
                    builder: (_) => const SpendGiftCardsSheet(),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: _compactModuleTile(
                  palette: palette,
                  icon: Icons.casino_outlined,
                  title: 'Daily Spin',
                  subtitle: '& Rewards',
                  accent: const Color(0xFFA78BFA),
                  onTap: () => Navigator.of(context).push(
                    MaterialPageRoute<void>(
                      builder: (_) => const RewardsScreen(),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _compactModuleTile({
    required ThemePalette palette,
    required IconData icon,
    required String title,
    required String subtitle,
    required Color accent,
    required VoidCallback onTap,
  }) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(11),
      child: Container(
        padding: const EdgeInsets.all(10),
        decoration: BoxDecoration(
          color: palette.background,
          borderRadius: BorderRadius.circular(11),
          border: Border.all(color: palette.border),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(icon, color: accent, size: 18),
            const SizedBox(height: 7),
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
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: Color(0xFF71717A),
                fontSize: 10,
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildAssetsSection(
    ThemePalette palette,
    List<ChainBalance> visibleBalances,
  ) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 8,
          runSpacing: 6,
          children: [
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Text(
                  'Crypto',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 15,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(width: 8),
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                  decoration: BoxDecoration(
                    color: palette.raisedSurface,
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(color: palette.border),
                  ),
                  child: Text(
                    '${visibleBalances.length} Networks',
                    style: const TextStyle(
                      color: Color(0xFFA1A1AA),
                      fontSize: 10,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
            InkWell(
              onTap: _openManageCrypto,
              borderRadius: BorderRadius.circular(6),
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
                child: Text(
                  'Manage Crypto',
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        if (_loading)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 42),
            child: Center(
              child: CircularProgressIndicator(
                color: palette.primary,
                strokeWidth: 2.5,
              ),
            ),
          )
        else
          Container(
            decoration: BoxDecoration(
              color: palette.surface,
              borderRadius: BorderRadius.circular(16),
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
                            borderRadius: BorderRadius.circular(16),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 15, vertical: 13),
                              child: Row(
                                children: [
                                  Container(
                                    width: 38,
                                    height: 38,
                                    decoration: BoxDecoration(
                                      color: col.withValues(alpha: 0.12),
                                      borderRadius: BorderRadius.circular(11),
                                      border: Border.all(
                                        color: col.withValues(alpha: 0.3),
                                      ),
                                    ),
                                    alignment: Alignment.center,
                                    child: Text(
                                      item.symbol,
                                      style: TextStyle(
                                        color: col,
                                        fontSize: 10.5,
                                        fontWeight: FontWeight.w800,
                                      ),
                                    ),
                                  ),
                                  const SizedBox(width: 12),
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment:
                                          CrossAxisAlignment.start,
                                      children: [
                                        Text(
                                          item.chainName,
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: const TextStyle(
                                            color: Colors.white,
                                            fontSize: 13.5,
                                            fontWeight: FontWeight.w600,
                                          ),
                                        ),
                                        const SizedBox(height: 3),
                                        Text(
                                          item.status,
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: const TextStyle(
                                            color: Color(0xFF71717A),
                                            fontSize: 11,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                  Column(
                                    crossAxisAlignment: CrossAxisAlignment.end,
                                    children: [
                                      Text(
                                        _hideBalance
                                            ? '••••'
                                            : '${item.balance} ${item.symbol}',
                                        style: const TextStyle(
                                          color: Colors.white,
                                          fontSize: 13.5,
                                          fontWeight: FontWeight.w600,
                                          fontFamily: 'monospace',
                                          fontFeatures: [
                                            FontFeature.tabularFigures(),
                                          ],
                                        ),
                                      ),
                                      const SizedBox(height: 3),
                                      Text(
                                        item.address.isEmpty
                                            ? 'Not configured'
                                            : 'Tap to copy',
                                        style: const TextStyle(
                                          color: Color(0xFF71717A),
                                          fontSize: 10,
                                        ),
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
                              indent: 64,
                              endIndent: 15,
                              color: palette.border,
                            ),
                        ],
                      );
                    }),
            ),
          ),
      ],
    );
  }

  Widget _quickAction({
    required ThemePalette palette,
    required IconData icon,
    required String label,
    required Color accent,
    VoidCallback? onTap,
    bool highlight = false,
  }) {
    return Expanded(
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 3),
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(14),
          child: Container(
            padding: const EdgeInsets.symmetric(vertical: 11, horizontal: 4),
            decoration: BoxDecoration(
              color: highlight
                  ? palette.primary.withValues(alpha: 0.14)
                  : palette.surface,
              borderRadius: BorderRadius.circular(14),
              border: Border.all(
                color: highlight
                    ? palette.primary.withValues(alpha: 0.55)
                    : palette.border,
              ),
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 30,
                  height: 30,
                  decoration: BoxDecoration(
                    color: accent.withValues(alpha: highlight ? 0.22 : 0.12),
                    borderRadius: BorderRadius.circular(9),
                  ),
                  child: Icon(icon, color: accent, size: 17),
                ),
                const SizedBox(height: 6),
                Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: highlight ? Colors.white : const Color(0xFFD4D4D8),
                    fontSize: 10.5,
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

class _SparklinePainter extends CustomPainter {
  const _SparklinePainter({required this.points, required this.color});

  final List<double> points;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.length < 2 || size.width <= 0 || size.height <= 0) return;
    final minV = points.reduce(min);
    final maxV = points.reduce(max);
    final range = max(maxV - minV, 0.000001);
    final dx = size.width / (points.length - 1);

    final linePath = Path();
    final fillPath = Path();
    for (var i = 0; i < points.length; i++) {
      final x = i * dx;
      final norm = (points[i] - minV) / range;
      final y = size.height - 2 - norm * (size.height - 4);
      if (i == 0) {
        linePath.moveTo(x, y);
        fillPath.moveTo(x, size.height);
        fillPath.lineTo(x, y);
      } else {
        linePath.lineTo(x, y);
        fillPath.lineTo(x, y);
      }
    }
    fillPath.lineTo(size.width, size.height);
    fillPath.close();

    canvas.drawPath(
      fillPath,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            color.withValues(alpha: 0.24),
            color.withValues(alpha: 0.0),
          ],
        ).createShader(Offset.zero & size),
    );
    canvas.drawPath(
      linePath,
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.6
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(covariant _SparklinePainter oldDelegate) =>
      oldDelegate.points != points || oldDelegate.color != color;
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
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
            decoration: BoxDecoration(
              color: const Color(0xFFF59E0B).withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(20),
              border: Border.all(
                color: const Color(0xFFF59E0B).withValues(alpha: 0.35),
              ),
            ),
            child: const Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.shield_outlined, color: Color(0xFFF59E0B), size: 13),
                SizedBox(width: 4),
                Text(
                  'Shield: Demo',
                  style: TextStyle(
                    color: Color(0xFFF59E0B),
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
  final ThemePalette palette;
  final IconData icon;
  final String title;
  final String subtitle;
  final Color accent;
  final VoidCallback? onTap;

  const _SuperAppHighlightCard({
    required this.palette,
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
      borderRadius: BorderRadius.circular(14),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(14),
        child: Ink(
          width: 164,
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: palette.border),
          ),
          child: Row(
            children: [
              Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: accent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: accent.withValues(alpha: 0.3)),
                ),
                child: Icon(icon, color: accent, size: 18),
              ),
              const SizedBox(width: 10),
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
                    const SizedBox(height: 2),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Color(0xFFA1A1AA),
                        fontSize: 10.5,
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
          backgroundColor: const Color(0xFFF43F5E),
        ),
      );
    } finally {
      if (mounted) setState(() => _savingAssetId = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    final query = _searchController.text.trim().toLowerCase();
    final filteredAssets = widget.assets.where((asset) {
      return query.isEmpty ||
          asset.chainName.toLowerCase().contains(query) ||
          asset.symbol.toLowerCase().contains(query);
    }).toList();

    return Container(
      height: MediaQuery.of(context).size.height * 0.78,
      decoration: BoxDecoration(
        color: palette.background,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(20)),
        border: Border.all(color: palette.border),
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
              const SizedBox(height: 16),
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
                            fontSize: 17,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        SizedBox(height: 3),
                        Text(
                          'Choose which assets appear in your wallet',
                          style: TextStyle(
                            color: Color(0xFFA1A1AA),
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
                style: const TextStyle(color: Colors.white, fontSize: 13),
                decoration: InputDecoration(
                  hintText: 'Search coins or networks',
                  prefixIcon:
                      const Icon(Icons.search, color: Color(0xFF71717A)),
                  suffixIcon: _searchController.text.isEmpty
                      ? null
                      : IconButton(
                          onPressed: () {
                            _searchController.clear();
                            setState(() {});
                          },
                          icon:
                              const Icon(Icons.close, color: Color(0xFF71717A)),
                        ),
                ),
              ),
              const SizedBox(height: 10),
              Expanded(
                child: filteredAssets.isEmpty
                    ? const Center(
                        child: Text(
                          'No matching assets',
                          style: TextStyle(color: Color(0xFFA1A1AA)),
                        ),
                      )
                    : ListView.separated(
                        itemCount: filteredAssets.length,
                        separatorBuilder: (_, __) => Divider(
                          height: 1,
                          color: palette.border,
                        ),
                        itemBuilder: (context, index) {
                          final asset = filteredAssets[index];
                          return Material(
                            type: MaterialType.transparency,
                            child: ListTile(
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
                                  color: Color(0xFFA1A1AA),
                                  fontSize: 11,
                                ),
                              ),
                              trailing: Switch.adaptive(
                                value:
                                    _visibleAssetIds.contains(asset.assetId),
                                onChanged: _savingAssetId != null
                                    ? null
                                    : (value) =>
                                        _setAssetVisibility(asset, value),
                                activeTrackColor: palette.primary,
                              ),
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