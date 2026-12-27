import 'dart:async';
import 'dart:convert';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;

import 'eqx_clean_merchant_tab.dart';
import 'eqx_easy_pay_sheet.dart';
import 'eqx_gasless_usdc_sheet.dart';
import 'eqx_multichain_vault.dart';
import 'eqx_pos_pay_any_coin.dart';
import 'eqx_swap_screen.dart';
import 'eqx_v2_rpc_sheet.dart';
import 'screens/auto_earn_screen.dart';
import 'screens/crypto_sip_screen.dart';
import 'screens/portfolio_analytics_screen.dart';
import 'screens/rewards_screen.dart';
import 'screens/scam_shield_screen.dart';
import 'services/canonical_asset_registry.dart';
import 'services/equinox_dex_service.dart';
import 'services/equinox_intent_service.dart';
import 'services/equinox_live_sync_engine.dart';
import 'services/equinox_rpc_service.dart';
import 'services/equinox_ws_service.dart';
import 'services/market_feed_service.dart';
import 'services/network_controller.dart';
import 'services/portfolio_analytics_service.dart';
import 'services/theme_controller.dart';
import 'theme/equinox_design_tokens.dart';
import 'widgets/ai_intent_command_bar.dart';
import 'widgets/buy_crypto_sheet.dart';
import 'widgets/equinox_3d_surface.dart';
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
  const EqxCleanWalletTab({
    super.key,
    this.eqxHttpClient,
    this.onOpenSwapIntent,
    this.onOpenPortfolio,
    this.onOpenLiquidity,
    this.swapDexService,
    this.initialUsdPrices,
    this.liveSyncEngine,
    this.wsService,
    this.fallbackPollInterval = const Duration(seconds: 3),
  });

  final http.Client? eqxHttpClient;
  final ValueChanged<EquinoxParsedIntent>? onOpenSwapIntent;
  final VoidCallback? onOpenPortfolio;
  final VoidCallback? onOpenLiquidity;
  final EquinoxDexService? swapDexService;
  final Map<String, double>? initialUsdPrices;
  final EquinoxLiveSyncEngine? liveSyncEngine;
  final EquinoxWsService? wsService;
  final Duration fallbackPollInterval;

  @override
  State<EqxCleanWalletTab> createState() => _EqxCleanWalletTabState();
}

class _EqxCleanWalletTabState extends State<EqxCleanWalletTab> {
  static const _featuredSymbols = [
    'BTCUSDT',
    'ETHUSDT',
    'BNBUSDT',
    'SOLUSDT',
    'DOTUSDT',
    'TONUSDT',
    'AVAXUSDT',
    'LINKUSDT',
  ];

  bool _loading = true;
  bool _hideBalance = false;
  bool _hideZeroOrSmall = false;
  bool _favoritesOnly = false;
  bool _claimingFaucet = false;
  bool _opIsBuy = true;
  FiatDisplayCurrency _displayCurrency = FiatDisplayCurrency.usd;
  String _selectedChainFilter = 'All Chains';
  int _lastNetworkEpoch = NetworkController.instance.cacheEpoch;
  int _lastBalanceRevision = NetworkController.instance.balanceRevision;
  int _eqxBalanceVersion = 0;
  String? _lastAppliedLiveBalanceEqx;
  late final EquinoxLiveSyncEngine _liveSync;
  late final bool _ownsLiveSync;
  StreamSubscription<String>? _receivedToastSub;
  String _chartSymbol = 'BTC';
  String _opAsset = 'BTC';
  final TextEditingController _opAmountCtrl = TextEditingController(text: '250');
  final TextEditingController _assetSearchCtrl = TextEditingController();

  MultiChainAddresses? _addrs;
  List<ChainBalance> _balances = [];
  Set<String> _visibleAssetIds = {};
  Set<String> _favoriteAssetIds = {};
  late Map<String, double> _liveUsdPrices;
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
      symbol: 'BNB',
      pair: 'BNB/USDT',
      price: 0,
      changePct: 0,
      sparkline: [1.0, 1.03, 1.01, 0.99, 1.02, 1.06, 1.08, 1.10],
    ),
  ];

  @override
  void initState() {
    super.initState();
    _liveUsdPrices = <String, double>{
      'USDT': 1.0,
      'USDC': 1.0,
      ...?widget.initialUsdPrices,
    };
    _ownsLiveSync = widget.liveSyncEngine == null;
    _liveSync = widget.liveSyncEngine ??
        EquinoxLiveSyncEngine(
          wsService: widget.wsService,
          httpClient: widget.eqxHttpClient,
          fallbackPollInterval: widget.fallbackPollInterval,
        );
    _liveSync.addListener(_onLiveSyncChanged);
    _receivedToastSub = _liveSync.receivedToasts.listen(_onReceivedToast);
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
    _liveSync.removeListener(_onLiveSyncChanged);
    unawaited(_receivedToastSub?.cancel());
    _receivedToastSub = null;
    if (_ownsLiveSync) {
      _liveSync.dispose();
    }
    _opAmountCtrl.dispose();
    _assetSearchCtrl.dispose();
    super.dispose();
  }

  void _onLiveSyncChanged() {
    if (!mounted) return;
    final config = NetworkController.instance.config;
    final liveBal = _liveSync.confirmedBalanceEqx;
    if (liveBal != null && liveBal != _lastAppliedLiveBalanceEqx) {
      _lastAppliedLiveBalanceEqx = liveBal;
      final addr = _addrs?.eqxAddress ?? '';
      final status = _liveSync.wsService.isConnected
          ? 'Live WS (${config.chainId})'
          : 'Live RPC (${config.chainId})';
      final updated = ChainBalance(
        chainName: config.name,
        symbol: config.symbol,
        address: addr,
        balance: liveBal,
        status: status,
      );
      setState(() {
        _applyEqxBalance(updated, config);
        _loading = false;
      });
    } else {
      setState(() {});
    }
  }

  void _onReceivedToast(String message) {
    if (!mounted) return;
    final messenger = ScaffoldMessenger.maybeOf(context);
    if (messenger == null) return;
    messenger.hideCurrentSnackBar();
    messenger.showSnackBar(
      SnackBar(
        key: const ValueKey('dashboard-received-toast'),
        behavior: SnackBarBehavior.floating,
        backgroundColor: const Color(0xFF059669),
        content: Text(
          message,
          style: const TextStyle(
            color: Colors.white,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    final controller = NetworkController.instance;
    if (controller.cacheEpoch != _lastNetworkEpoch) {
      _lastNetworkEpoch = controller.cacheEpoch;
      _lastBalanceRevision = controller.balanceRevision;
      _lastAppliedLiveBalanceEqx = null;
      final shouldPoll = controller.backgroundPollingEnabled;
      setState(() {
        _addrs = null;
        _balances = [];
        _loading = shouldPoll;
      });
      if (shouldPoll) {
        _loadRealVault();
      }
      return;
    }
    if (controller.balanceRevision != _lastBalanceRevision) {
      _lastBalanceRevision = controller.balanceRevision;
      if (controller.backgroundPollingEnabled) {
        unawaited(_refreshEqxBalanceOnly());
      }
      return;
    }
    setState(() {});
  }

  Future<Set<String>?> _safeLoadVisibleAssetIds() async {
    try {
      return await EqxMultiChainVault.loadVisibleAssetIds();
    } catch (_) {
      return null;
    }
  }

  Future<Set<String>> _safeLoadFavoriteAssetIds() async {
    try {
      return await EqxMultiChainVault.loadFavoriteAssetIds();
    } catch (_) {
      return <String>{};
    }
  }

  Future<bool> _safeLoadHideSmallBalances() async {
    try {
      return await EqxMultiChainVault.loadHideSmallBalances();
    } catch (_) {
      return false;
    }
  }

  Future<void> _toggleFavoriteAsset(String assetId) async {
    final next = Set<String>.from(_favoriteAssetIds);
    if (next.contains(assetId)) {
      next.remove(assetId);
    } else {
      next.add(assetId);
    }
    setState(() => _favoriteAssetIds = next);
    await EqxMultiChainVault.saveFavoriteAssetIds(next);
  }

  Future<void> _toggleHideSmallBalances(bool value) async {
    setState(() => _hideZeroOrSmall = value);
    await EqxMultiChainVault.saveHideSmallBalances(value);
  }

  Set<String> _buildVisibleAssetIds(
    List<ChainBalance> list,
    Set<String>? savedVisibleAssetIds,
    EquinoxNetworkConfig config,
  ) {
    return {
      ...(savedVisibleAssetIds ??
          list.map((balance) => balance.assetId).toSet()),
      ...list
          .where((balance) => balance.symbol == config.symbol)
          .map((balance) => balance.assetId),
    };
  }

  void _applyEqxBalance(
    ChainBalance eqxBalance,
    EquinoxNetworkConfig config, {
    Set<String>? savedVisibleAssetIds,
  }) {
    _eqxBalanceVersion += 1;
    final updated = List<ChainBalance>.from(_balances);
    final idx = updated.indexWhere(
      (b) => b.symbol == config.symbol || b.symbol == 'EQX',
    );
    if (idx >= 0) {
      updated[idx] = eqxBalance;
    } else {
      updated.add(eqxBalance);
    }
    _balances = updated;
    if (_visibleAssetIds.isEmpty) {
      _visibleAssetIds = _buildVisibleAssetIds(
        updated,
        savedVisibleAssetIds,
        config,
      );
    } else {
      _visibleAssetIds = {..._visibleAssetIds, eqxBalance.assetId};
    }
  }

  Future<MultiChainAddresses> _ensureAddresses(
    EquinoxNetworkConfig config,
  ) async {
    final existing = _addrs;
    if (existing != null &&
        existing.addressPrefix == config.addressPrefix &&
        existing.chainId == config.chainId) {
      return existing;
    }
    final seed = await EqxMultiChainVault.requireUnlockedSeed();
    return EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
  }

  void _applyFetchedEqxBalance(
    ChainBalance eqxBalance,
    EquinoxNetworkConfig config, {
    Set<String>? savedVisibleAssetIds,
  }) {
    _liveSync.syncExternalConfirmedBalance(eqxBalance.balance);
    _lastAppliedLiveBalanceEqx = eqxBalance.balance;
    _applyEqxBalance(
      eqxBalance,
      config,
      savedVisibleAssetIds: savedVisibleAssetIds,
    );
  }

  Future<void> _refreshEqxBalanceOnly() async {
    final controller = NetworkController.instance;
    final config = controller.config;
    final requestEpoch = controller.cacheEpoch;
    try {
      final addrs = await _ensureAddresses(config);
      final eqxBalance = await EqxMultiChainVault.fetchEqxBalance(
        addrs,
        networkConfig: config,
        httpClient: widget.eqxHttpClient,
      );
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _addrs = addrs;
        _applyFetchedEqxBalance(eqxBalance, config);
        _loading = false;
      });
    } catch (_) {}
  }

  Future<void> _loadRealVault() async {
    final controller = NetworkController.instance;
    final config = controller.config;
    final requestEpoch = controller.cacheEpoch;
    if (!_loading && _balances.isEmpty) {
      setState(() => _loading = true);
    }
    if (controller.backgroundPollingEnabled && !controller.checkingNodeHealth) {
      unawaited(controller.refreshNodeHealth(httpClient: widget.eqxHttpClient));
    }
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() => _addrs = addrs);
      if (controller.backgroundPollingEnabled) {
        unawaited(
          _liveSync.start(
            primaryAddress: addrs.eqxAddress,
            secondaryAddress: addrs.standardEqxAddress,
          ),
        );
      }

      final startEqxVersion = _eqxBalanceVersion;
      final savedVisibleAssetIdsFuture = _safeLoadVisibleAssetIds();
      final savedFavoritesFuture = _safeLoadFavoriteAssetIds();
      final savedHideSmallFuture = _safeLoadHideSmallBalances();
      final allBalancesFuture = EqxMultiChainVault.fetchAllBalances(
        addrs,
        networkConfig: config,
        eqxHttpClient: widget.eqxHttpClient,
      );

      final eqxBalance = await EqxMultiChainVault.fetchEqxBalance(
        addrs,
        networkConfig: config,
        httpClient: widget.eqxHttpClient,
      );
      final savedVisibleAssetIds = await savedVisibleAssetIdsFuture;
      final savedFavorites = await savedFavoritesFuture;
      final savedHideSmall = await savedHideSmallFuture;
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      _liveSync.seedBaselineIfEmpty(eqxBalance.balance);
      setState(() {
        _addrs = addrs;
        _favoriteAssetIds = savedFavorites;
        _hideZeroOrSmall = savedHideSmall;
        if (_eqxBalanceVersion == startEqxVersion) {
          _lastAppliedLiveBalanceEqx = eqxBalance.balance;
          _applyEqxBalance(
            eqxBalance,
            config,
            savedVisibleAssetIds: savedVisibleAssetIds,
          );
        }
        _loading = false;
      });

      final list = await allBalancesFuture;
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      final merged = List<ChainBalance>.from(list);
      if (_eqxBalanceVersion != startEqxVersion) {
        final newerEqx = _balances
            .where((b) => b.symbol == config.symbol || b.symbol == 'EQX')
            .firstOrNull;
        if (newerEqx != null) {
          final eqxIdx = merged.indexWhere(
            (b) => b.symbol == config.symbol || b.symbol == 'EQX',
          );
          if (eqxIdx >= 0) {
            merged[eqxIdx] = newerEqx;
          } else {
            merged.add(newerEqx);
          }
        }
      }
      setState(() {
        _addrs = addrs;
        _balances = merged;
        _visibleAssetIds = _buildVisibleAssetIds(
          merged,
          savedVisibleAssetIds,
          config,
        );
        _loading = false;
      });
    } catch (_) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() {
          _addrs = null;
          _loading = false;
        });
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
          setState(() {
            _spots = parsed;
            for (final s in parsed) {
              if (s.price > 0) {
                _liveUsdPrices[s.symbol.toUpperCase()] = s.price;
              }
            }
          });
          return;
        }
      }

      // 2. Fallback to Coinbase Exchange 24h stats
      const cbCoins = ['BTC', 'ETH', 'SOL', 'TON', 'AVAX', 'LINK'];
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
        setState(() {
          _spots = parsed;
          for (final s in parsed) {
            if (s.price > 0) {
              _liveUsdPrices[s.symbol.toUpperCase()] = s.price;
            }
          }
        });
      }
    } catch (_) {
      // Keep graceful offline sparklines if all feeds are unreachable.
    }
  }

  Future<void> _claimTestnetFaucet() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    if (!config.faucetEnabled) return;

    setState(() => _claimingFaucet = true);
    try {
      final addrs = await _ensureAddresses(config);
      final address = addrs.eqxAddress;
      if (address.isEmpty) return;

      await EquinoxRpcService(
        networkConfig: config,
        httpClient: widget.eqxHttpClient,
      ).requestTestnetFaucet(recipientAddress: address);
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Testnet ${config.symbol} faucet request submitted!'),
          backgroundColor: const Color(0xFF059669),
        ),
      );
      final eqxBalance = await EqxMultiChainVault.fetchEqxBalance(
        addrs,
        networkConfig: config,
        httpClient: widget.eqxHttpClient,
      );
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _addrs = addrs;
        _applyFetchedEqxBalance(eqxBalance, config);
        _loading = false;
      });
      if (_balances.length <= 1) {
        unawaited(_loadRealVault());
      }
    } catch (e) {
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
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
        favoriteAssetIds: _favoriteAssetIds,
        onVisibilityChanged: _saveVisibleAssetIds,
        onFavoriteToggled: _toggleFavoriteAsset,
      ),
    );
  }

  List<PortfolioPosition> _buildLivePortfolioPositions(
    EquinoxNetworkConfig netConfig,
  ) {
    final positions = <PortfolioPosition>[];
    for (final item in _balances) {
      final spec = CanonicalAssetRegistry.resolve(
        chainName: item.chainName,
        symbol: item.symbol,
      );
      final qty = double.tryParse(item.balance.trim()) ?? 0.0;
      final price = _unitPriceForAsset(item, spec) ?? spec.referencePriceUsd;
      final changePct = _change24hForAsset(item, spec);
      if (qty > 0) {
        positions.add(
          PortfolioPosition(
            asset: spec,
            quantity: qty,
            avgCostUsd: price > 0 ? price * 0.92 : 0.0,
            currentPriceUsd: price,
            change24hPct: changePct,
            bucket: PortfolioBucket.spot,
            protocolLabel: spec.nativeNetwork,
          ),
        );
      }
    }
    if (positions.isEmpty) {
      return PortfolioAnalyticsScreen.defaultDemoPositions(
        livePrices: _liveUsdPrices,
        isTestnet: netConfig.isTestnet,
      );
    }
    return positions;
  }

  void _openPortfolioScreen() {
    if (widget.onOpenPortfolio != null) {
      widget.onOpenPortfolio!();
      return;
    }
    final netConfig = NetworkController.instance.config;
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => PortfolioAnalyticsScreen(
          positions: _buildLivePortfolioPositions(netConfig),
          initialCurrency: _displayCurrency,
          hideBalances: _hideBalance,
          showAppBar: true,
        ),
      ),
    );
  }

  void _openSwapForPair({
    String? fromSymbol,
    String? toSymbol,
    bool openLiquidity = false,
  }) {
    if (!openLiquidity &&
        fromSymbol != null &&
        toSymbol != null &&
        widget.onOpenSwapIntent != null) {
      widget.onOpenSwapIntent!(
        EquinoxParsedIntent(
          kind: EquinoxIntentKind.swap,
          source: EquinoxIntentSource.aiCommandBar,
          rawInput: 'swap 1 $fromSymbol to $toSymbol',
          amount: 1.0,
          fromToken: fromSymbol,
          toToken: toSymbol,
        ),
      );
      return;
    }
    if (openLiquidity && widget.onOpenLiquidity != null) {
      widget.onOpenLiquidity!();
      return;
    }
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: palette.background,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      builder: (ctx) => SizedBox(
        height: MediaQuery.of(ctx).size.height * 0.9,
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
            const SizedBox(height: 8),
            Expanded(
              child: EqxSwapScreen(
                dexService: widget.swapDexService,
                initialFromSymbol: fromSymbol,
                initialToSymbol: toSymbol,
                initialSectionIndex: openLiquidity ? 3 : 0,
              ),
            ),
          ],
        ),
      ),
    );
  }

  void _openSendSheet({
    String? initialAsset,
    String? initialAmount,
    String? initialRecipient,
    String? initialNote,
    String? intentSourceLabel,
  }) {
    final netCtrl = NetworkController.instance;
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => EqxEasyPaySheet(
        initialAsset:
            initialAsset ?? (netCtrl.isTestnet ? netCtrl.symbol : null),
        initialAmount: initialAmount,
        initialRecipient: initialRecipient,
        initialNote: initialNote,
        intentSourceLabel: intentSourceLabel,
        httpClient: widget.eqxHttpClient,
      ),
    );
  }

  Future<void> _executeParsedIntent(EquinoxParsedIntent intent) async {
    await EquinoxDeepLinkController.applyNetworkHintIfNeeded(
      intent.networkHint,
    );
    if (!mounted) return;

    if (intent.kind == EquinoxIntentKind.send) {
      _openSendSheet(
        initialAsset: intent.asset,
        initialAmount: intent.amountText,
        initialRecipient: intent.recipient,
        initialNote: intent.memo,
        intentSourceLabel: intent.source == EquinoxIntentSource.deepLink
            ? 'equinox://pay Deep Link'
            : 'AI Intent Command',
      );
      return;
    }

    if (widget.onOpenSwapIntent != null) {
      widget.onOpenSwapIntent!(intent);
      return;
    }

    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: palette.background,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      builder: (ctx) => SizedBox(
        height: MediaQuery.of(ctx).size.height * 0.88,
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
            const SizedBox(height: 8),
            Expanded(
              child: EqxSwapScreen(
                dexService: widget.swapDexService,
                initialFromSymbol: intent.fromToken,
                initialToSymbol: intent.toToken,
                initialAmount: intent.amountText,
                initialFeeTierBps: intent.feeTierBps,
                initialHookId: intent.hookId,
              ),
            ),
          ],
        ),
      ),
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

  void _openReceiveSheet([String? initialChain]) {
    showSingleCoinLockedReceiveSheet(context, initialChain: initialChain);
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
      case 'TON':
        return const Color(0xFF0098EA);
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
    final registeredTokens = theme.extension<EquinoxDesignTokens>();
    final tokens = registeredTokens ??
        ThemeController.designTokensFor(ThemeController.currentSkin);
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

    final body = RefreshIndicator(
      color: tokens.accentPrimary,
      backgroundColor: tokens.bgSurfaceElevated,
      onRefresh: () async {
        await Future.wait([_loadRealVault(), _loadMarketSpots()]);
      },
      child: LayoutBuilder(
        builder: (context, constraints) {
          final layout = EquinoxPlatformLayout.fromWidth(
            constraints.maxWidth,
            components: tokens.components,
          );
          final isWide = constraints.maxWidth >= 860;
          if (isWide) {
            return _buildDesktopHybridDashboard(
              tokens: tokens,
              layout: layout,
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
            tokens: tokens,
            layout: layout,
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

    if (registeredTokens != null) {
      return body;
    }
    return Theme(
      data: theme.copyWith(
        extensions: <ThemeExtension<dynamic>>[tokens],
      ),
      child: body,
    );
  }

  /// Ambient architectural backdrop with 2 ultra-subtle radial light orbs
  /// harmonized to the active Obsidian / Gold / OLED skin.
  Widget _buildAmbientBackdrop(
    EquinoxDesignTokens tokens, {
    required Widget child,
  }) {
    final isOled = tokens.skin == EquinoxSkin.oled;
    final topOrbAlpha = isOled ? 0.035 : 0.075;
    final bottomOrbAlpha = isOled ? 0.025 : 0.06;

    return ColoredBox(
      color: tokens.bgCanvas,
      child: Stack(
        fit: StackFit.expand,
        children: [
          Positioned(
            top: -130,
            right: -95,
            child: IgnorePointer(
              child: Container(
                key: const ValueKey('dashboard-ambient-orb-top'),
                width: 340,
                height: 340,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: RadialGradient(
                    colors: [
                      tokens.accentPrimary.withValues(alpha: topOrbAlpha),
                      tokens.accentPrimary
                          .withValues(alpha: topOrbAlpha * 0.25),
                      Colors.transparent,
                    ],
                    stops: const [0.0, 0.5, 1.0],
                  ),
                ),
              ),
            ),
          ),
          Positioned(
            bottom: -150,
            left: -110,
            child: IgnorePointer(
              child: Container(
                key: const ValueKey('dashboard-ambient-orb-bottom'),
                width: 380,
                height: 380,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: RadialGradient(
                    colors: [
                      tokens.accentSecondary.withValues(alpha: bottomOrbAlpha),
                      tokens.shadowAmbient
                          .withValues(alpha: bottomOrbAlpha * 0.4),
                      Colors.transparent,
                    ],
                    stops: const [0.0, 0.52, 1.0],
                  ),
                ),
              ),
            ),
          ),
          child,
        ],
      ),
    );
  }

  // Hybrid VeeWallet + Coinbase Desktop Dashboard (>= 860px content width)
  Widget _buildDesktopHybridDashboard({
    required EquinoxDesignTokens tokens,
    required EquinoxPlatformLayout layout,
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
  }) {
    return _buildAmbientBackdrop(
      tokens,
      child: SingleChildScrollView(
        padding: EdgeInsets.fromLTRB(
          layout.screenGutter,
          18,
          layout.screenGutter,
          28,
        ),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 1420),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                const TestnetModeBanner(),
                if (netConfig.isTestnet) SizedBox(height: layout.bentoGap),
                AiIntentCommandBar(
                  palette: palette,
                  onExecuteIntent: (intent) =>
                      unawaited(_executeParsedIntent(intent)),
                ),
                SizedBox(height: layout.bentoGap),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    // Left Main Column (Balance + 3 Sparklines + Live Chart + Assets)
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _buildHorizonBalanceCard(
                            tokens: tokens,
                            layout: layout,
                            palette: palette,
                            netConfig: netConfig,
                            netColor: netColor,
                            visibleBalances: visibleBalances,
                            eqxBal: eqxBal,
                            eqxAddr: eqxAddr,
                            shortAddr: shortAddr,
                            isDesktop: true,
                          ),
                          SizedBox(height: layout.bentoGap),
                          _buildQuickActionsRow(tokens, palette),
                          SizedBox(height: layout.bentoGap),
                          _buildDesktopSparklineRow(tokens, layout, palette),
                          SizedBox(height: layout.bentoGap),
                          // Embedded Live Candlestick Chart
                          ArchitecturalGlassCard(
                            radius: layout.cardRadius,
                            padding: EdgeInsets.zero,
                            child: SizedBox(
                              height: 320,
                              child: ClipRRect(
                                borderRadius:
                                    BorderRadius.circular(layout.cardRadius),
                                child: ProCandlestickChart(
                                  key: const ValueKey(
                                    'dashboard-pro-candlestick-chart',
                                  ),
                                  symbol: _chartSymbol,
                                  initialInterval: '15m',
                                ),
                              ),
                            ),
                          ),
                          SizedBox(height: layout.bentoGap + 2),
                          _buildAssetsSection(
                            tokens,
                            layout,
                            palette,
                            visibleBalances,
                          ),
                        ],
                      ),
                    ),
                    SizedBox(width: layout.bentoGap + 2),
                    // Right Sidebar Column (Quick Operations + Top Movers + Super-App)
                    SizedBox(
                      width: 320,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _buildQuickOperationsCard(tokens, layout, palette),
                          SizedBox(height: layout.bentoGap),
                          _buildTopMoversCard(tokens, layout, palette),
                          SizedBox(height: layout.bentoGap),
                          _buildSuperAppGridCard(tokens, layout, palette),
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
  }

  // Mobile & Extension Popup Dashboard (< 860px)
  Widget _buildMobileDashboard({
    required ThemeData theme,
    required EquinoxDesignTokens tokens,
    required EquinoxPlatformLayout layout,
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
  }) {
    final isExtension =
        layout.platformClass == EquinoxPlatformClass.extensionPopup;
    return _buildAmbientBackdrop(
      tokens,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 680),
          child: ListView(
            key: const ValueKey('dashboard-mobile-scroll'),
            padding: EdgeInsets.fromLTRB(
              layout.screenGutter,
              isExtension ? 10 : 12,
              layout.screenGutter,
              32,
            ),
            children: [
              const TestnetModeBanner(),
              if (netConfig.isTestnet) SizedBox(height: layout.bentoGap),
              AiIntentCommandBar(
                palette: palette,
                compact: true,
                onExecuteIntent: (intent) =>
                    unawaited(_executeParsedIntent(intent)),
              ),
              SizedBox(height: layout.bentoGap + 2),
              _buildHorizonBalanceCard(
                tokens: tokens,
                layout: layout,
                palette: palette,
                netConfig: netConfig,
                netColor: netColor,
                visibleBalances: visibleBalances,
                eqxBal: eqxBal,
                eqxAddr: eqxAddr,
                shortAddr: shortAddr,
                isDesktop: false,
              ),
              SizedBox(height: layout.bentoGap + 2),
              _buildQuickActionsRow(tokens, palette),
              SizedBox(height: layout.bentoGap + 2),
              // Horizontal Sparkline Strip
              SizedBox(
                height: 136,
                child: ListView.separated(
                  scrollDirection: Axis.horizontal,
                  itemCount: min(3, _spots.length),
                  separatorBuilder: (_, __) =>
                      SizedBox(width: layout.bentoGap),
                  itemBuilder: (context, idx) => SizedBox(
                    width: 168,
                    child: _buildSparklineCard(
                      tokens,
                      layout,
                      palette,
                      _spots[idx],
                    ),
                  ),
                ),
              ),
              SizedBox(height: layout.bentoGap + 2),
              // Super-App Modules Strip
              SizedBox(
                height: 84,
                child: ListView(
                  scrollDirection: Axis.horizontal,
                  children: [
                    _SuperAppHighlightCard(
                      palette: palette,
                      icon: Icons.savings_outlined,
                      title: 'Auto-Earn',
                      subtitle: '6% APY Yield',
                      accent: tokens.statusSuccessText,
                      onTap: () => Navigator.of(context).push(
                        MaterialPageRoute<void>(
                          builder: (_) => const AutoEarnScreen(),
                        ),
                      ),
                    ),
                    SizedBox(width: layout.bentoGap),
                    _SuperAppHighlightCard(
                      palette: palette,
                      icon: Icons.autorenew_rounded,
                      title: 'Crypto SIP',
                      subtitle: 'Scheduled DCA',
                      accent: tokens.statusInfoText,
                      onTap: () => Navigator.of(context).push(
                        MaterialPageRoute<void>(
                          builder: (_) => const CryptoSipScreen(),
                        ),
                      ),
                    ),
                    SizedBox(width: layout.bentoGap),
                    _SuperAppHighlightCard(
                      palette: palette,
                      icon: Icons.card_giftcard_rounded,
                      title: 'Spend',
                      subtitle: 'Gift Cards',
                      accent: tokens.statusWarningText,
                      onTap: () => showModalBottomSheet<void>(
                        context: context,
                        isScrollControlled: true,
                        backgroundColor: Colors.transparent,
                        builder: (_) => const SpendGiftCardsSheet(),
                      ),
                    ),
                    SizedBox(width: layout.bentoGap),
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
              SizedBox(height: layout.bentoGap + 6),
              _buildAssetsSection(tokens, layout, palette, visibleBalances),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildReceiveFab(EquinoxDesignTokens tokens, {double size = 38}) {
    return Tooltip(
      message: 'Receive / Deposit',
      child: InkWell(
        onTap: _openReceiveSheet,
        borderRadius: BorderRadius.circular(size / 2),
        child: Container(
          width: size,
          height: size,
          decoration: BoxDecoration(
            gradient: tokens.gradientPrimaryCta,
            shape: BoxShape.circle,
            boxShadow: tokens.elevationCtaGlow,
          ),
          child: Icon(
            Icons.add_rounded,
            color: tokens.onAccentPrimary,
            size: size * 0.56,
          ),
        ),
      ),
    );
  }

  Widget _buildHorizonBalanceCard({
    required EquinoxDesignTokens tokens,
    required EquinoxPlatformLayout layout,
    required ThemePalette palette,
    required EquinoxNetworkConfig netConfig,
    required Color netColor,
    required List<ChainBalance> visibleBalances,
    required String eqxBal,
    required String eqxAddr,
    required String shortAddr,
    required bool isDesktop,
  }) {
    final isExtension =
        layout.platformClass == EquinoxPlatformClass.extensionPopup;
    final parsedEqx = double.tryParse(eqxBal.trim()) ?? 0.0;
    BigInt eqxAtomic = BigInt.zero;
    try {
      if (parsedEqx > 0) {
        eqxAtomic = EquinoxRpcService.parseDecimalEqxToAtomic(
          parsedEqx.toStringAsFixed(8),
        );
      }
    } catch (_) {}

    double availableUsd = 0.0;
    double weighted24hUsd = 0.0;
    for (final item in _balances) {
      final qty = double.tryParse(item.balance.trim()) ?? 0.0;
      if (qty <= 0) continue;
      final spec = CanonicalAssetRegistry.resolve(
        chainName: item.chainName,
        symbol: item.symbol,
      );
      final price = _unitPriceForAsset(item, spec) ?? spec.referencePriceUsd;
      final valUsd = qty * price;
      availableUsd += valUsd;
      final chg = _change24hForAsset(item, spec);
      final prevVal = chg <= -99.9 ? valUsd : valUsd / (1.0 + chg / 100.0);
      weighted24hUsd += (valUsd - prevVal);
    }

    // Include representative LP/Locked balance if EQX node reports unconfirmed/locked.
    final lockedLpUsd = _liveSync.hasPendingIncoming ? 0.0 : 0.0;
    final totalUsd = availableUsd + lockedLpUsd;
    final leadSpot = _spots.isNotEmpty ? _spots.first : null;
    final changePct = totalUsd > 0 && (totalUsd - weighted24hUsd) > 0
        ? (weighted24hUsd / (totalUsd - weighted24hUsd)) * 100.0
        : (leadSpot?.changePct ?? 0.0);
    final changeUp = changePct >= 0;
    final changeColor =
        changeUp ? tokens.statusSuccessText : tokens.statusDangerText;

    final eqxPrice = _liveUsdPrices[netConfig.symbol.toUpperCase()] ??
        _liveUsdPrices['EQX'] ??
        CanonicalAssetRegistry.equinox.referencePriceUsd;
    final totalFormatted = PortfolioAnalyticsService.formatCurrencyFromUsd(
      totalUsd,
      _displayCurrency,
      hidden: _hideBalance,
      eqxPriceUsd: eqxPrice,
      eqxTicker: netConfig.symbol,
    );
    final availableFormatted = PortfolioAnalyticsService.formatCurrencyFromUsd(
      availableUsd,
      _displayCurrency,
      hidden: _hideBalance,
      eqxPriceUsd: eqxPrice,
      eqxTicker: netConfig.symbol,
    );
    final lockedFormatted = PortfolioAnalyticsService.formatCurrencyFromUsd(
      lockedLpUsd,
      _displayCurrency,
      hidden: _hideBalance,
      eqxPriceUsd: eqxPrice,
      eqxTicker: netConfig.symbol,
    );
    final dualEqxDisplay = _hideBalance
        ? '••••••'
        : EquinoxRpcService.formatDualEqxEqi(
            eqxAtomic,
            isTestnet: netConfig.isTestnet,
            coinSymbol: netConfig.symbol,
          );

    return Interactive3DTiltCard(
      key: const ValueKey('dashboard-portfolio-vault-card'),
      radius: layout.heroRadius,
      padding: EdgeInsets.all(isDesktop ? 22 : (isExtension ? 13 : 16)),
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
                      width: 6.5,
                      height: 6.5,
                      decoration: BoxDecoration(
                        color: netColor,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 7),
                    Flexible(
                      child: Text(
                        '${netConfig.symbol} Portfolio Vault',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: tokens.typography.label.copyWith(
                          color: tokens.textSecondary,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    const SizedBox(width: 6),
                    InkWell(
                      key: const ValueKey('dashboard-privacy-eye-btn'),
                      borderRadius: BorderRadius.circular(12),
                      onTap: () => setState(() => _hideBalance = !_hideBalance),
                      child: Padding(
                        padding: const EdgeInsets.all(2),
                        child: Icon(
                          _hideBalance
                              ? Icons.visibility_off_outlined
                              : Icons.visibility_outlined,
                          color: tokens.textMuted,
                          size: 16,
                        ),
                      ),
                    ),
                  ],
                ),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    // Currency Switcher: USD / INR / EQX
                    Container(
                      padding: const EdgeInsets.all(2),
                      decoration: BoxDecoration(
                        color: tokens.bgInputWell.withValues(alpha: 0.8),
                        borderRadius: EquinoxRadii.borderPill,
                        border: Border.all(
                          color: tokens.borderHairline,
                          width: tokens.borderWidthHairline,
                        ),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          for (final curr in const [
                            (FiatDisplayCurrency.usd, 'USD'),
                            (FiatDisplayCurrency.inr, 'INR'),
                            (FiatDisplayCurrency.eqx, 'EQX'),
                          ])
                            InkWell(
                              key: ValueKey('dashboard-currency-${curr.$2}'),
                              borderRadius: EquinoxRadii.borderPill,
                              onTap: () =>
                                  setState(() => _displayCurrency = curr.$1),
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 7,
                                  vertical: 2.5,
                                ),
                                decoration: BoxDecoration(
                                  color: _displayCurrency == curr.$1
                                      ? tokens.accentPrimary
                                      : Colors.transparent,
                                  borderRadius: EquinoxRadii.borderPill,
                                ),
                                child: Text(
                                  curr.$2,
                                  style: TextStyle(
                                    color: _displayCurrency == curr.$1
                                        ? tokens.onAccentPrimary
                                        : tokens.textMuted,
                                    fontSize: 9.5,
                                    fontWeight: FontWeight.w800,
                                  ),
                                ),
                              ),
                            ),
                        ],
                      ),
                    ),
                    if (!isDesktop) const NetworkSwitcherPill(compact: true),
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
          SizedBox(height: isExtension ? 10 : 12),
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    // Primary Total Fiat Balance (USD/INR/EQX) + Privacy Mask
                    FittedBox(
                      fit: BoxFit.scaleDown,
                      alignment: Alignment.centerLeft,
                      child: Text(
                        _loading ? '••••••' : totalFormatted,
                        key: const ValueKey('dashboard-total-fiat-balance'),
                        style: tokens.typography.displayHero.copyWith(
                          fontSize: isDesktop ? 36 : (isExtension ? 28 : 32),
                          fontWeight: FontWeight.w800,
                          letterSpacing: -1.1,
                          color: tokens.textPrimary,
                        ),
                      ),
                    ),
                    const SizedBox(height: 5),
                    // Equinox Dual-Unit (EQX + eqi / teqi)
                    Text(
                      _loading ? '••••••' : dualEqxDisplay,
                      key: const ValueKey('dashboard-dual-unit-eqx'),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: tokens.typography.numericSmall.copyWith(
                        color: tokens.accentPrimary,
                        fontSize: isExtension ? 11 : 12,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 8),
                    Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        InkWell(
                          key: const ValueKey('dashboard-24h-pnl-badge'),
                          borderRadius: EquinoxRadii.borderPill,
                          onTap: _openPortfolioScreen,
                          child: Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 8,
                              vertical: 3.5,
                            ),
                            decoration: BoxDecoration(
                              color: tokens.bgInputWell.withValues(alpha: 0.72),
                              borderRadius: EquinoxRadii.borderPill,
                              border: Border.all(
                                color: changeColor.withValues(alpha: 0.35),
                                width: tokens.borderWidthHairline,
                              ),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Flexible(
                                  child: Text(
                                    _hideBalance
                                        ? '•••• 24h'
                                        : '${PortfolioAnalyticsService.formatSignedCurrencyFromUsd(weighted24hUsd, _displayCurrency, eqxPriceUsd: eqxPrice, eqxTicker: netConfig.symbol)} (${changeUp ? '+' : ''}${changePct.toStringAsFixed(2)}%) 24h',
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: tokens.typography.caption.copyWith(
                                      color: changeColor,
                                      fontWeight: FontWeight.w700,
                                      fontSize: 10.5,
                                    ),
                                  ),
                                ),
                                const SizedBox(width: 4),
                                Icon(
                                  Icons.chevron_right_rounded,
                                  size: 13,
                                  color: changeColor,
                                ),
                              ],
                            ),
                          ),
                        ),
                        if (!_loading && !_hideBalance && eqxBal == '—')
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 7,
                              vertical: 3.5,
                            ),
                            decoration: BoxDecoration(
                              color: tokens.bgInputWell.withValues(alpha: 0.72),
                              borderRadius: EquinoxRadii.borderPill,
                              border: Border.all(
                                color: tokens.borderHairline,
                                width: tokens.borderWidthHairline,
                              ),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Icon(
                                  Icons.cloud_off_rounded,
                                  size: 10.5,
                                  color: tokens.textMuted,
                                ),
                                const SizedBox(width: 4),
                                Text(
                                  'Offline',
                                  style: tokens.typography.caption.copyWith(
                                    color: tokens.textMuted,
                                    fontSize: 10,
                                  ),
                                ),
                              ],
                            ),
                          ),
                      ],
                    ),
                  ],
                ),
              ),
              SizedBox(width: isExtension ? 8 : 14),
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Isometric3DVaultSculpture(
                    key: const ValueKey('dashboard-3d-vault-sculpture'),
                    size: isDesktop ? 102 : (isExtension ? 56 : 72),
                  ),
                  SizedBox(width: isDesktop ? 12 : 6),
                  _buildReceiveFab(
                    tokens,
                    size: isDesktop ? 38 : (isExtension ? 30 : 34),
                  ),
                ],
              ),
            ],
          ),
          const SizedBox(height: 10),
          // Available vs Locked / LP Breakdown
          Container(
            key: const ValueKey('dashboard-available-locked-row'),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
            decoration: BoxDecoration(
              color: tokens.bgInputWell.withValues(alpha: 0.65),
              borderRadius: EquinoxRadii.borderSm,
              border: Border.all(
                color: tokens.borderHairline,
                width: tokens.borderWidthHairline,
              ),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    'Available: $availableFormatted',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: tokens.typography.numericSmall.copyWith(
                      color: tokens.textSecondary,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                Container(
                  width: 1,
                  height: 12,
                  color: tokens.borderHairline,
                  margin: const EdgeInsets.symmetric(horizontal: 8),
                ),
                Expanded(
                  child: Text(
                    'Locked / LP: $lockedFormatted',
                    textAlign: TextAlign.right,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: tokens.typography.numericSmall.copyWith(
                      color: tokens.textMuted,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 10),
          // 4 Hero Quick Action Buttons: Send, Receive, Swap, LP
          Row(
            key: const ValueKey('hero-quick-actions-row'),
            children: [
              _heroQuickButton(
                tokens: tokens,
                label: 'Send',
                icon: Icons.arrow_upward_rounded,
                onTap: _openSendSheet,
              ),
              const SizedBox(width: 6),
              _heroQuickButton(
                tokens: tokens,
                label: 'Receive',
                icon: Icons.arrow_downward_rounded,
                onTap: _openReceiveSheet,
              ),
              const SizedBox(width: 6),
              _heroQuickButton(
                tokens: tokens,
                label: 'Swap',
                icon: Icons.swap_horiz_rounded,
                primary: true,
                onTap: () => _openSwapForPair(
                  fromSymbol: netConfig.symbol,
                  toSymbol: 'USDT',
                ),
              ),
              const SizedBox(width: 6),
              _heroQuickButton(
                tokens: tokens,
                label: 'LP',
                icon: Icons.water_drop_outlined,
                onTap: () => _openSwapForPair(openLiquidity: true),
              ),
            ],
          ),
          if (!_hideBalance && _liveSync.hasPendingIncoming) ...[
            const SizedBox(height: 10),
            Container(
              key: const ValueKey('dashboard-pending-badge'),
              padding: const EdgeInsets.symmetric(
                horizontal: 10,
                vertical: 4.5,
              ),
              decoration: BoxDecoration(
                color: tokens.bgInputWell.withValues(alpha: 0.78),
                borderRadius: EquinoxRadii.borderPill,
                border: Border.all(
                  color: tokens.statusSuccessText.withValues(alpha: 0.28),
                  width: tokens.borderWidthHairline,
                ),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.bolt_rounded,
                    size: 13,
                    color: tokens.statusSuccessText,
                  ),
                  const SizedBox(width: 5),
                  Flexible(
                    child: Text(
                      _liveSync.pendingBadgeText(netConfig.symbol),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: tokens.typography.numericSmall.copyWith(
                        color: tokens.statusSuccessText,
                        fontSize: 11,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
          SizedBox(height: isExtension ? 10 : 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              InkWell(
                onTap: () {
                  showModalBottomSheet<void>(
                    context: context,
                    isScrollControlled: true,
                    backgroundColor: tokens.bgCanvas,
                    shape: const RoundedRectangleBorder(
                      borderRadius: BorderRadius.vertical(
                        top: Radius.circular(EquinoxRadii.bentoMd),
                      ),
                    ),
                    builder: (_) => EqxV2UtilitySheet(
                      initialEndpoint: netConfig.rpcUrl,
                      initialTab: 2,
                    ),
                  );
                },
                borderRadius: EquinoxRadii.borderPill,
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 5,
                  ),
                  decoration: BoxDecoration(
                    color: tokens.bgInputWell.withValues(alpha: 0.78),
                    borderRadius: EquinoxRadii.borderPill,
                    border: Border.all(
                      color: tokens.borderHairline,
                      width: tokens.borderWidthHairline,
                    ),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Container(
                        width: 6,
                        height: 6,
                        decoration: BoxDecoration(
                          color: NetworkController.instance.nodeOnline
                              ? tokens.statusSuccessText
                              : netColor,
                          shape: BoxShape.circle,
                        ),
                      ),
                      const SizedBox(width: 6),
                      Flexible(
                        child: Text(
                          () {
                            final netCtrl = NetworkController.instance;
                            final chain =
                                netCtrl.liveChainId ?? netConfig.chainId;
                            if (netCtrl.nodeOnline) {
                              final height = netCtrl.liveTipHeight;
                              return height != null
                                  ? 'Online • Chain $chain • #$height'
                                  : 'Online • Chain $chain • ${netConfig.rpcEndpointLabel}';
                            }
                            return 'Chain $chain • ${netConfig.rpcEndpointLabel}';
                          }(),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: tokens.typography.caption.copyWith(
                            color: NetworkController.instance.nodeOnline
                                ? tokens.statusSuccessText
                                : tokens.textSecondary,
                            fontSize: 10,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              if (eqxAddr.isNotEmpty)
                InkWell(
                  onTap: () => _copy('${netConfig.symbol} Address', eqxAddr),
                  borderRadius: EquinoxRadii.borderPill,
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 5,
                    ),
                    decoration: BoxDecoration(
                      color: tokens.bgInputWell.withValues(alpha: 0.78),
                      borderRadius: EquinoxRadii.borderPill,
                      border: Border.all(
                        color: tokens.borderHairline,
                        width: tokens.borderWidthHairline,
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Flexible(
                          child: Text(
                            shortAddr,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: tokens.typography.monoHash.copyWith(
                              color: tokens.textSecondary,
                              fontSize: 10.5,
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        Icon(
                          Icons.copy_rounded,
                          size: 12,
                          color: tokens.textMuted,
                        ),
                      ],
                    ),
                  ),
                ),
              if (netConfig.faucetEnabled)
                InkWell(
                  key: const ValueKey('wallet-testnet-faucet-btn'),
                  onTap: _claimingFaucet ? null : _claimTestnetFaucet,
                  borderRadius: EquinoxRadii.borderPill,
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 5,
                    ),
                    decoration: BoxDecoration(
                      color: tokens.bgInputWell.withValues(alpha: 0.78),
                      borderRadius: EquinoxRadii.borderPill,
                      border: Border.all(
                        color: NetworkColors.testnetCyberCyan
                            .withValues(alpha: 0.28),
                        width: tokens.borderWidthHairline,
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Icon(
                          Icons.water_drop_outlined,
                          size: 12.5,
                          color: NetworkColors.testnetCyberCyan,
                        ),
                        const SizedBox(width: 5),
                        Flexible(
                          child: Text(
                            _claimingFaucet
                                ? 'Requesting tEQX...'
                                : 'Testnet Faucet (Claim tEQX)',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: tokens.typography.caption.copyWith(
                              color: NetworkColors.testnetCyberCyan,
                              fontSize: 10.5,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _heroQuickButton({
    required EquinoxDesignTokens tokens,
    required String label,
    required IconData icon,
    required VoidCallback onTap,
    bool primary = false,
  }) {
    return Expanded(
      child: InkWell(
        key: ValueKey('hero-quick-$label'),
        borderRadius: EquinoxRadii.borderSm,
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 4),
          decoration: BoxDecoration(
            color: primary
                ? tokens.accentPrimary.withValues(alpha: 0.16)
                : tokens.bgInputWell.withValues(alpha: 0.75),
            borderRadius: EquinoxRadii.borderSm,
            border: Border.all(
              color: primary
                  ? tokens.accentPrimary.withValues(alpha: 0.45)
                  : tokens.borderHairline,
              width: tokens.borderWidthHairline,
            ),
          ),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Icon(
                icon,
                size: 13,
                color: primary ? tokens.accentPrimary : tokens.textPrimary,
              ),
              const SizedBox(width: 4),
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: primary ? tokens.accentPrimary : tokens.textPrimary,
                    fontSize: 11,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildQuickActionsRow(
    EquinoxDesignTokens tokens,
    ThemePalette palette,
  ) {
    return Row(
      children: [
        Expanded(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Spatial3DActionTile(
              icon: Icons.arrow_upward_rounded,
              label: 'Send',
              accent: tokens.accentSecondary,
              onTap: _openSendSheet,
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Spatial3DActionTile(
              icon: Icons.add_rounded,
              label: 'Buy',
              highlight: true,
              accent: tokens.accentPrimary,
              onTap: _openBuySheet,
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Spatial3DActionTile(
              icon: Icons.arrow_downward_rounded,
              label: 'Receive',
              accent: tokens.statusInfoText,
              onTap: _openReceiveSheet,
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Spatial3DActionTile(
              icon: Icons.shopping_cart_outlined,
              label: 'Pay',
              accent: tokens.statusWarningText,
              onTap: () {
                showModalBottomSheet<void>(
                  context: context,
                  isScrollControlled: true,
                  backgroundColor: Colors.transparent,
                  builder: (_) => const EqxPosPayEntrySheet(),
                );
              },
            ),
          ),
        ),
        Expanded(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 2),
            child: Spatial3DActionTile(
              icon: Icons.bolt_rounded,
              label: 'Gasless',
              accent: const Color(0xFFA78BFA),
              onTap: () {
                showModalBottomSheet<void>(
                  context: context,
                  isScrollControlled: true,
                  backgroundColor: Colors.transparent,
                  builder: (_) => const EqxGaslessUsdcSheet(),
                );
              },
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildDesktopSparklineRow(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
  ) {
    final topThree = _spots.take(3).toList();
    return Row(
      children: [
        for (var i = 0; i < topThree.length; i++) ...[
          Expanded(
            child: _buildSparklineCard(tokens, layout, palette, topThree[i]),
          ),
          if (i < topThree.length - 1) SizedBox(width: layout.bentoGap),
        ],
      ],
    );
  }

  Widget _buildSparklineCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
    _MarketSpot spot,
  ) {
    final active = _chartSymbol == spot.symbol;
    final up = spot.changePct >= 0;
    final trendCol = up ? tokens.statusSuccessText : tokens.statusDangerText;
    final coinCol = _coinColor(spot.symbol);

    return ArchitecturalGlassCard(
      radius: EquinoxRadii.bentoSm,
      padding: const EdgeInsets.all(13),
      active: active,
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
              backgroundColor: tokens.bgCanvas,
              child: ProCandlestickChart(
                symbol: spot.symbol,
                initialInterval: '15m',
                isFullscreen: true,
              ),
            ),
          );
        }
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Row(
                  children: [
                    Container(
                      width: 26,
                      height: 26,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: LinearGradient(
                          begin: Alignment.topLeft,
                          end: Alignment.bottomRight,
                          colors: [
                            coinCol.withValues(alpha: 0.24),
                            coinCol.withValues(alpha: 0.08),
                          ],
                        ),
                        border: Border.all(
                          color: coinCol.withValues(alpha: 0.35),
                        ),
                      ),
                      alignment: Alignment.center,
                      child: Text(
                        spot.symbol.substring(0, min(3, spot.symbol.length)),
                        style: TextStyle(
                          color: coinCol,
                          fontSize: 8.5,
                          fontWeight: FontWeight.w900,
                        ),
                      ),
                    ),
                    const SizedBox(width: 7),
                    Flexible(
                      child: Text(
                        spot.pair,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: tokens.typography.label.copyWith(
                          color: tokens.textPrimary,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 4),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 6, vertical: 2.5),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell.withValues(alpha: 0.72),
                  borderRadius: EquinoxRadii.borderPill,
                  border: Border.all(
                    color: tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Text(
                  '${up ? '+' : ''}${spot.changePct.toStringAsFixed(2)}%',
                  style: tokens.typography.caption.copyWith(
                    color: trendCol,
                    fontSize: 9.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          SizedBox(
            height: 34,
            width: double.infinity,
            child: CustomPaint(
              painter: _SparklinePainter(
                points: spot.sparkline,
                color: trendCol,
              ),
            ),
          ),
          const SizedBox(height: 8),
          Text(
            spot.price > 0
                ? '\$${spot.price.toStringAsFixed(spot.price < 10 ? 3 : 2)}'
                : 'Live Feed',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: tokens.typography.numericMedium.copyWith(
              color: tokens.textPrimary,
              fontSize: 13,
            ),
          ),
        ],
      ),
    );
  }

  // Right Column Card 1: Pro Exchange Quick Operations Panel
  Widget _buildQuickOperationsCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
  ) {
    final activeSpot = _spots.where((s) => s.symbol == _opAsset).firstOrNull;
    final price = activeSpot?.price ?? 0;
    final usdAmount = double.tryParse(_opAmountCtrl.text.trim()) ?? 0;
    final estCrypto = (price > 0 && usdAmount > 0) ? (usdAmount / price) : 0.0;

    return ArchitecturalGlassCard(
      key: const ValueKey('dashboard-operations-card'),
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'Operations',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: tokens.typography.titleSmall.copyWith(
                    color: tokens.textPrimary,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.all(3),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell,
                  borderRadius: const BorderRadius.all(Radius.circular(10)),
                  border: Border.all(
                    color: tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _opModePill(tokens, 'Buy', _opIsBuy,
                        () => setState(() => _opIsBuy = true)),
                    _opModePill(tokens, 'Send', !_opIsBuy,
                        () => setState(() => _opIsBuy = false)),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          Text(
            'Amount (USD)',
            style: tokens.typography.caption.copyWith(
              color: tokens.textSecondary,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 6),
          TextField(
            controller: _opAmountCtrl,
            keyboardType: const TextInputType.numberWithOptions(decimal: true),
            onChanged: (_) => setState(() {}),
            style: tokens.typography.numericMedium.copyWith(
              color: tokens.textPrimary,
              fontSize: 15,
            ),
            decoration: InputDecoration(
              isDense: true,
              filled: true,
              fillColor: tokens.bgInputWell,
              contentPadding:
                  const EdgeInsets.symmetric(horizontal: 12, vertical: 12),
              prefixText: '\$ ',
              prefixStyle: TextStyle(
                color: tokens.accentPrimary,
                fontWeight: FontWeight.w700,
              ),
              suffixText: 'USD',
              suffixStyle: tokens.typography.caption.copyWith(
                color: tokens.textMuted,
                fontWeight: FontWeight.w700,
              ),
              enabledBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(tokens.components.inputRadius),
                borderSide: BorderSide(color: tokens.borderInteractive),
              ),
              focusedBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(tokens.components.inputRadius),
                borderSide: BorderSide(
                  color: tokens.borderFocus,
                  width: tokens.components.inputFocusWidth,
                ),
              ),
            ),
          ),
          const SizedBox(height: 12),
          Text(
            'Asset (Estimated)',
            style: tokens.typography.caption.copyWith(
              color: tokens.textSecondary,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 6),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
            decoration: tokens.inputWellDecoration(),
            child: Row(
              children: [
                DropdownButtonHideUnderline(
                  child: DropdownButton<String>(
                    value: _opAsset,
                    dropdownColor: tokens.bgSurfaceElevated,
                    isDense: true,
                    style: tokens.typography.label.copyWith(
                      color: tokens.textPrimary,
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
                const SizedBox(width: 8),
                Expanded(
                  child: Align(
                    alignment: Alignment.centerRight,
                    child: Text(
                      estCrypto > 0 ? estCrypto.toStringAsFixed(5) : '0.00000',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: tokens.typography.numericMedium.copyWith(
                        color: tokens.textPrimary,
                        fontSize: 13.5,
                      ),
                    ),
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
            style: tokens.typography.caption.copyWith(
              color: tokens.textMuted,
              fontSize: 10.5,
            ),
          ),
          const SizedBox(height: 14),
          EqxHoverSurface(
            borderRadius: BorderRadius.circular(tokens.components.ctaRadius),
            onTap: _opIsBuy ? _openBuySheet : _openSendSheet,
            builder: (context, hovered) => Container(
              constraints: BoxConstraints(minHeight: layout.ctaMinHeight),
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
              decoration: tokens.primaryCtaDecoration(hovered: hovered),
              alignment: Alignment.center,
              child: Text(
                _opIsBuy ? 'Continue to Buy $_opAsset' : 'Continue to Send',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                textAlign: TextAlign.center,
                style: tokens.typography.numericMedium.copyWith(
                  color: tokens.onAccentPrimary,
                  fontWeight: FontWeight.w800,
                  fontSize: 13.5,
                  letterSpacing: -0.1,
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _opModePill(
    EquinoxDesignTokens tokens,
    String label,
    bool active,
    VoidCallback onTap,
  ) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(8),
      child: AnimatedContainer(
        duration: EquinoxMotion.fast,
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 5.5),
        decoration: BoxDecoration(
          gradient: active ? tokens.gradientPrimaryCta : null,
          borderRadius: BorderRadius.circular(8),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: active ? tokens.onAccentPrimary : tokens.textSecondary,
            fontSize: 11,
            fontWeight: FontWeight.w800,
          ),
        ),
      ),
    );
  }

  // Right Column Card 2: Top Movers Architectural Bento Card
  Widget _buildTopMoversCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
  ) {
    final movers = List<_MarketSpot>.from(_spots)
      ..sort((a, b) => b.changePct.abs().compareTo(a.changePct.abs()));
    return ArchitecturalGlassCard(
      key: const ValueKey('dashboard-top-movers-card'),
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'Top Movers',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: tokens.typography.titleSmall.copyWith(
                    color: tokens.textPrimary,
                    fontSize: 14.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              const SizedBox(width: 8),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell.withValues(alpha: 0.72),
                  borderRadius: EquinoxRadii.borderPill,
                  border: Border.all(
                    color: tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Text(
                  '24h Live',
                  style: tokens.typography.caption.copyWith(
                    color: tokens.accentPrimary,
                    fontSize: 10,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          for (var i = 0; i < min(5, movers.length); i++) ...[
            _moverRow(tokens, movers[i]),
            if (i < min(5, movers.length) - 1)
              Divider(height: 12, color: tokens.borderHairline),
          ],
        ],
      ),
    );
  }

  Widget _moverRow(EquinoxDesignTokens tokens, _MarketSpot spot) {
    final up = spot.changePct >= 0;
    final col = up ? tokens.statusSuccessText : tokens.statusDangerText;
    final coinCol = _coinColor(spot.symbol);
    return EqxHoverSurface(
      borderRadius: BorderRadius.circular(10),
      onTap: () => setState(() => _chartSymbol = spot.symbol),
      builder: (context, hovered) => Container(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 5),
        decoration: BoxDecoration(
          color: hovered
              ? tokens.bgSurfaceRaised.withValues(alpha: 0.5)
              : Colors.transparent,
          borderRadius: BorderRadius.circular(10),
        ),
        child: Row(
          children: [
            Container(
              width: 30,
              height: 30,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: coinCol.withValues(alpha: 0.14),
                border: Border.all(color: coinCol.withValues(alpha: 0.30)),
              ),
              alignment: Alignment.center,
              child: Text(
                spot.symbol.substring(0, min(3, spot.symbol.length)),
                style: TextStyle(
                  color: coinCol,
                  fontSize: 8.5,
                  fontWeight: FontWeight.w900,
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
                    style: tokens.typography.label.copyWith(
                      color: tokens.textPrimary,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  Text(
                    spot.pair,
                    style: tokens.typography.caption.copyWith(
                      color: tokens.textMuted,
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
                  style: tokens.typography.numericSmall.copyWith(
                    color: tokens.textPrimary,
                    fontSize: 12,
                  ),
                ),
                const SizedBox(height: 2),
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 6, vertical: 1.5),
                  decoration: BoxDecoration(
                    color: tokens.bgInputWell.withValues(alpha: 0.72),
                    borderRadius: EquinoxRadii.borderPill,
                  ),
                  child: Text(
                    '${up ? '+' : ''}${spot.changePct.toStringAsFixed(2)}%',
                    style: tokens.typography.caption.copyWith(
                      color: col,
                      fontSize: 10,
                      fontWeight: FontWeight.w600,
                    ),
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
  Widget _buildSuperAppGridCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
  ) {
    return ArchitecturalGlassCard(
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Explore & Earn',
            style: tokens.typography.titleSmall.copyWith(
              color: tokens.textPrimary,
              fontSize: 14,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: _compactModuleTile(
                  tokens: tokens,
                  icon: Icons.savings_outlined,
                  title: 'Auto-Earn',
                  subtitle: '6% APY',
                  accent: tokens.statusSuccessText,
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
                  tokens: tokens,
                  icon: Icons.autorenew_rounded,
                  title: 'Crypto SIP',
                  subtitle: 'DCA Plan',
                  accent: tokens.statusInfoText,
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
                  tokens: tokens,
                  icon: Icons.card_giftcard_rounded,
                  title: 'Spend',
                  subtitle: 'Gift Cards',
                  accent: tokens.statusWarningText,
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
                  tokens: tokens,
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
    required EquinoxDesignTokens tokens,
    required IconData icon,
    required String title,
    required String subtitle,
    required Color accent,
    required VoidCallback onTap,
  }) {
    return EqxHoverSurface(
      borderRadius: EquinoxRadii.borderSm,
      onTap: onTap,
      builder: (context, hovered) => Container(
        padding: const EdgeInsets.all(10),
        decoration: BoxDecoration(
          color: tokens.bgInputWell,
          borderRadius: EquinoxRadii.borderSm,
          border: Border.all(
            color: hovered
                ? accent.withValues(alpha: 0.42)
                : tokens.borderHairline,
            width: tokens.borderWidthHairline,
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Container(
              width: 28,
              height: 28,
              decoration: BoxDecoration(
                color: accent.withValues(alpha: 0.14),
                borderRadius: EquinoxRadii.borderXs,
              ),
              child: Icon(icon, color: accent, size: 16),
            ),
            const SizedBox(height: 7),
            Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: tokens.typography.label.copyWith(
                color: tokens.textPrimary,
                fontWeight: FontWeight.w700,
              ),
            ),
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: tokens.typography.caption.copyWith(
                color: tokens.textMuted,
                fontSize: 10,
              ),
            ),
          ],
        ),
      ),
    );
  }

  bool _matchesChainFilter(ChainBalance item) {
    final spec = CanonicalAssetRegistry.resolve(
      chainName: item.chainName,
      symbol: item.symbol,
    );
    return CanonicalAssetRegistry.matchesFilter(
      spec: spec,
      filterKeyOrGroup: _selectedChainFilter,
      rawChainName: item.chainName,
      rawSymbol: item.symbol,
    );
  }

  String _receiveChainCodeForAsset(ChainBalance item) {
    return ReceiveAssetCatalog.resolveCode(
      chainName: item.chainName,
      symbol: item.symbol,
    );
  }

  double? _unitPriceForAsset(ChainBalance item, CanonicalAssetSpec spec) {
    final live = _liveUsdPrices[item.symbol.toUpperCase()];
    if (live != null && live > 0) return live;
    final canonLive = _liveUsdPrices[spec.symbol.toUpperCase()];
    if (canonLive != null && canonLive > 0) return canonLive;
    return null;
  }

  double _change24hForAsset(ChainBalance item, CanonicalAssetSpec spec) {
    final upperSym = item.symbol.toUpperCase();
    for (final s in _spots) {
      if (s.symbol.toUpperCase() == upperSym ||
          s.symbol.toUpperCase() == spec.symbol.toUpperCase()) {
        return s.changePct;
      }
    }
    return spec.default24hChangePct;
  }

  bool _isSmallOrZeroBalance(ChainBalance item, CanonicalAssetSpec spec) {
    final parsed = double.tryParse(item.balance.trim()) ?? 0.0;
    if (parsed <= 0) return true;
    final price = _unitPriceForAsset(item, spec) ?? spec.referencePriceUsd;
    if (price > 0 && (parsed * price) < 1.0) return true;
    return false;
  }

  String _formatSpotUnitPrice(double unitPrice) {
    return unitPrice >= 100
        ? '\$${unitPrice.toStringAsFixed(2)}'
        : '\$${unitPrice.toStringAsFixed(3)}';
  }

  void _openAssetDetailSheet(
    ChainBalance item,
    CanonicalAssetSpec spec,
    EquinoxDesignTokens tokens,
    EquinoxNetworkConfig netConfig,
  ) {
    final receiveCode = _receiveChainCodeForAsset(item);
    final unitPrice = _unitPriceForAsset(item, spec) ?? spec.referencePriceUsd;
    final changePct = _change24hForAsset(item, spec);
    final changeUp = changePct >= 0;
    final changeCol =
        changeUp ? tokens.statusSuccessText : tokens.statusDangerText;
    final qty = double.tryParse(item.balance.trim()) ?? 0.0;
    final eqxPrice = _liveUsdPrices[netConfig.symbol.toUpperCase()] ??
        _liveUsdPrices['EQX'] ??
        CanonicalAssetRegistry.equinox.referencePriceUsd;
    final fiatVal = qty > 0 && unitPrice > 0
        ? PortfolioAnalyticsService.formatCurrencyFromUsd(
            qty * unitPrice,
            _displayCurrency,
            hidden: _hideBalance,
            eqxPriceUsd: eqxPrice,
            eqxTicker: netConfig.symbol,
          )
        : (_hideBalance ? '••••' : '\$0.00');

    showModalBottomSheet<void>(
      context: context,
      backgroundColor: tokens.bgSurfaceElevated,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
        side: BorderSide(color: tokens.borderHairline),
      ),
      builder: (ctx) => SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(18, 14, 18, 22),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Center(
                child: Container(
                  width: 40,
                  height: 4,
                  decoration: BoxDecoration(
                    color: Colors.white24,
                    borderRadius: BorderRadius.circular(4),
                  ),
                ),
              ),
              const SizedBox(height: 16),
              Row(
                children: [
                  Container(
                    width: 42,
                    height: 42,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      color: spec.accentColor.withValues(alpha: 0.16),
                      border: Border.all(
                        color: spec.accentColor.withValues(alpha: 0.45),
                      ),
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      item.symbol,
                      style: TextStyle(
                        color: spec.accentColor,
                        fontSize: 11,
                        fontWeight: FontWeight.w900,
                      ),
                    ),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          spec.titleWithSymbol(item.symbol),
                          key: const ValueKey('asset-detail-title'),
                          style: tokens.typography.titleSmall.copyWith(
                            color: tokens.textPrimary,
                            fontWeight: FontWeight.w800,
                          ),
                        ),
                        const SizedBox(height: 3),
                        Row(
                          children: [
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 7,
                                vertical: 2,
                              ),
                              decoration: BoxDecoration(
                                color: tokens.bgInputWell,
                                borderRadius: EquinoxRadii.borderPill,
                                border: Border.all(color: tokens.borderHairline),
                              ),
                              child: Text(
                                spec.nativeNetwork,
                                key: const ValueKey('asset-detail-network'),
                                style: tokens.typography.caption.copyWith(
                                  color: tokens.textSecondary,
                                  fontSize: 10.5,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                            ),
                            const SizedBox(width: 6),
                            Text(
                              spec.defaultPair,
                              key: const ValueKey('asset-detail-pair'),
                              style: tokens.typography.numericSmall.copyWith(
                                color: tokens.accentPrimary,
                                fontSize: 11,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              Container(
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell,
                  borderRadius: EquinoxRadii.borderSm,
                  border: Border.all(color: tokens.borderHairline),
                ),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Live Spot Price',
                          style: tokens.typography.caption.copyWith(
                            color: tokens.textMuted,
                            fontSize: 10.5,
                          ),
                        ),
                        const SizedBox(height: 3),
                        Row(
                          children: [
                            Text(
                              _formatSpotUnitPrice(unitPrice),
                              style: tokens.typography.numericMedium.copyWith(
                                color: tokens.textPrimary,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                            const SizedBox(width: 6),
                            Text(
                              '${changeUp ? '+' : ''}${changePct.toStringAsFixed(2)}%',
                              style: tokens.typography.caption.copyWith(
                                color: changeCol,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ],
                        ),
                      ],
                    ),
                    Column(
                      crossAxisAlignment: CrossAxisAlignment.end,
                      children: [
                        Text(
                          _hideBalance
                              ? '••••'
                              : '${item.balance} ${item.symbol}',
                          style: tokens.typography.numericMedium.copyWith(
                            color: tokens.textPrimary,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const SizedBox(height: 3),
                        Text(
                          fiatVal,
                          style: tokens.typography.caption.copyWith(
                            color: tokens.textSecondary,
                          ),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 14),
              Row(
                children: [
                  Expanded(
                    child: ElevatedButton.icon(
                      key: const ValueKey('asset-detail-swap-btn'),
                      onPressed: () {
                        Navigator.of(ctx).pop();
                        _openSwapForPair(
                          fromSymbol: spec.defaultBase,
                          toSymbol: spec.defaultQuote,
                        );
                      },
                      icon: const Icon(Icons.swap_horiz_rounded, size: 17),
                      label: Text('Swap ${spec.defaultPair}'),
                      style: ElevatedButton.styleFrom(
                        backgroundColor: tokens.accentPrimary,
                        foregroundColor: tokens.onAccentPrimary,
                        padding: const EdgeInsets.symmetric(vertical: 12),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(12),
                        ),
                      ),
                    ),
                  ),
                  if (item.address.isNotEmpty) ...[
                    const SizedBox(width: 10),
                    OutlinedButton.icon(
                      onPressed: () {
                        Navigator.of(ctx).pop();
                        _openReceiveSheet(receiveCode);
                      },
                      icon: const Icon(Icons.qr_code_2_rounded, size: 17),
                      label: const Text('Receive'),
                      style: OutlinedButton.styleFrom(
                        foregroundColor: tokens.textPrimary,
                        side: BorderSide(color: tokens.borderHairline),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 14,
                          vertical: 12,
                        ),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(12),
                        ),
                      ),
                    ),
                  ],
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildAssetsSection(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
    List<ChainBalance> visibleBalances,
  ) {
    final isExtension =
        layout.platformClass == EquinoxPlatformClass.extensionPopup;
    final netConfig = NetworkController.instance.config;
    final eqxPrice = _liveUsdPrices[netConfig.symbol.toUpperCase()] ??
        _liveUsdPrices['EQX'] ??
        CanonicalAssetRegistry.equinox.referencePriceUsd;
    final searchQuery = _assetSearchCtrl.text.trim();

    final filteredBalances = visibleBalances.where((item) {
      final spec = CanonicalAssetRegistry.resolve(
        chainName: item.chainName,
        symbol: item.symbol,
      );
      if (!_matchesChainFilter(item)) return false;
      if (_favoritesOnly && !_favoriteAssetIds.contains(item.assetId)) {
        return false;
      }
      if (_hideZeroOrSmall && _isSmallOrZeroBalance(item, spec)) {
        return false;
      }
      return CanonicalAssetRegistry.matchesSearch(
        spec: spec,
        query: searchQuery,
        activeSymbol: item.symbol,
      );
    }).toList();

    // Keep pinned favorites (★) at the top while preserving order otherwise.
    filteredBalances.sort((a, b) {
      final favA = _favoriteAssetIds.contains(a.assetId) ? 0 : 1;
      final favB = _favoriteAssetIds.contains(b.assetId) ? 0 : 1;
      return favA.compareTo(favB);
    });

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
                Text(
                  'All Coins',
                  style: tokens.typography.titleSmall.copyWith(
                    color: tokens.textPrimary,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(width: 8),
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                  decoration: BoxDecoration(
                    color: tokens.bgInputWell.withValues(alpha: 0.72),
                    borderRadius: EquinoxRadii.borderPill,
                    border: Border.all(
                      color: tokens.borderHairline,
                      width: tokens.borderWidthHairline,
                    ),
                  ),
                  child: Text(
                    '${filteredBalances.length} Assets',
                    style: tokens.typography.caption.copyWith(
                      color: tokens.textMuted,
                      fontSize: 10,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                InkWell(
                  key: const ValueKey('all-coins-portfolio-btn'),
                  onTap: _openPortfolioScreen,
                  borderRadius: BorderRadius.circular(8),
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: tokens.bgInputWell,
                      borderRadius: BorderRadius.circular(8),
                      border: Border.all(color: tokens.borderHairline),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.pie_chart_outline_rounded,
                          size: 13,
                          color: tokens.accentPrimary,
                        ),
                        const SizedBox(width: 4),
                        Text(
                          'Portfolio',
                          style: tokens.typography.caption.copyWith(
                            color: tokens.textSecondary,
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
                InkWell(
                  key: const ValueKey('all-coins-manage-btn'),
                  onTap: _openManageCrypto,
                  borderRadius: BorderRadius.circular(8),
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: tokens.accentPrimary.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(8),
                      border: Border.all(
                        color: tokens.accentPrimary.withValues(alpha: 0.35),
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.add_rounded,
                          size: 14,
                          color: tokens.accentPrimary,
                        ),
                        const SizedBox(width: 3),
                        Text(
                          'Manage Coins',
                          style: tokens.typography.label.copyWith(
                            color: tokens.accentPrimary,
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ],
        ),
        const SizedBox(height: 10),
        // Horizontal Network Filter Chips (All Networks, Equinox, Bitcoin, Ethereum, Solana, Polkadot, ...)
        SingleChildScrollView(
          key: const ValueKey('dashboard-chain-filter-scroll'),
          scrollDirection: Axis.horizontal,
          child: Row(
            children: CanonicalAssetRegistry.networkFilterChips.map((chip) {
              final selected = _selectedChainFilter == chip.keyId;
              return Padding(
                padding: const EdgeInsets.only(right: 6),
                child: ChoiceChip(
                  key: ValueKey('dashboard-chain-filter-${chip.keyId}'),
                  label: Text(
                    chip.label,
                    style: TextStyle(
                      color: selected
                          ? tokens.onAccentPrimary
                          : tokens.textSecondary,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  selected: selected,
                  showCheckmark: false,
                  selectedColor: tokens.accentPrimary,
                  backgroundColor: tokens.bgSurfaceRaised,
                  side: BorderSide(
                    color:
                        selected ? tokens.accentPrimary : tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                  materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                  padding:
                      const EdgeInsets.symmetric(horizontal: 8, vertical: 0),
                  onSelected: (_) {
                    setState(() => _selectedChainFilter = chip.keyId);
                  },
                ),
              );
            }).toList(),
          ),
        ),
        const SizedBox(height: 10),
        // Search + Hide Zero / Small Balances + Favorites Filter
        Wrap(
          spacing: 8,
          runSpacing: 8,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            SizedBox(
              width: isExtension ? double.infinity : 220,
              child: TextField(
                key: const ValueKey('all-coins-search-input'),
                controller: _assetSearchCtrl,
                onChanged: (_) => setState(() {}),
                style: tokens.typography.body.copyWith(
                  color: tokens.textPrimary,
                  fontSize: 12.5,
                ),
                decoration: InputDecoration(
                  isDense: true,
                  filled: true,
                  fillColor: tokens.bgInputWell,
                  hintText: 'Search coin or network...',
                  hintStyle: tokens.typography.caption.copyWith(
                    color: tokens.textMuted,
                    fontSize: 11.5,
                  ),
                  prefixIcon: Icon(
                    Icons.search_rounded,
                    size: 16,
                    color: tokens.textMuted,
                  ),
                  suffixIcon: searchQuery.isEmpty
                      ? null
                      : IconButton(
                          icon: Icon(
                            Icons.close_rounded,
                            size: 15,
                            color: tokens.textMuted,
                          ),
                          onPressed: () {
                            _assetSearchCtrl.clear();
                            setState(() {});
                          },
                        ),
                  contentPadding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 9,
                  ),
                  enabledBorder: OutlineInputBorder(
                    borderRadius: EquinoxRadii.borderSm,
                    borderSide: BorderSide(color: tokens.borderHairline),
                  ),
                  focusedBorder: OutlineInputBorder(
                    borderRadius: EquinoxRadii.borderSm,
                    borderSide: BorderSide(color: tokens.accentPrimary),
                  ),
                ),
              ),
            ),
            FilterChip(
              key: const ValueKey('all-coins-hide-small-toggle'),
              selected: _hideZeroOrSmall,
              showCheckmark: false,
              avatar: Icon(
                _hideZeroOrSmall
                    ? Icons.visibility_off_rounded
                    : Icons.filter_alt_outlined,
                size: 14,
                color: _hideZeroOrSmall
                    ? tokens.onAccentPrimary
                    : tokens.textSecondary,
              ),
              label: ConstrainedBox(
                constraints: BoxConstraints(maxWidth: isExtension ? 220 : 280),
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: Alignment.centerLeft,
                  child: Text(
                    'Hide Zero / Small Balances',
                    style: TextStyle(
                      color: _hideZeroOrSmall
                          ? tokens.onAccentPrimary
                          : tokens.textSecondary,
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ),
              selectedColor: tokens.accentPrimary,
              backgroundColor: tokens.bgSurfaceRaised,
              side: BorderSide(
                color: _hideZeroOrSmall
                    ? tokens.accentPrimary
                    : tokens.borderHairline,
              ),
              materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
              onSelected: (val) => unawaited(_toggleHideSmallBalances(val)),
            ),
            FilterChip(
              key: const ValueKey('all-coins-favorites-filter'),
              selected: _favoritesOnly,
              showCheckmark: false,
              avatar: Icon(
                _favoritesOnly ? Icons.star_rounded : Icons.star_border_rounded,
                size: 15,
                color: _favoritesOnly
                    ? tokens.onAccentPrimary
                    : const Color(0xFFF5B731),
              ),
              label: Text(
                'Favorites',
                style: TextStyle(
                  color: _favoritesOnly
                      ? tokens.onAccentPrimary
                      : tokens.textSecondary,
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                ),
              ),
              selectedColor: tokens.accentPrimary,
              backgroundColor: tokens.bgSurfaceRaised,
              side: BorderSide(
                color: _favoritesOnly
                    ? tokens.accentPrimary
                    : tokens.borderHairline,
              ),
              materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
              onSelected: (val) => setState(() => _favoritesOnly = val),
            ),
          ],
        ),
        const SizedBox(height: 10),
        if (_loading)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 42),
            child: Center(
              child: CircularProgressIndicator(
                color: tokens.accentPrimary,
                strokeWidth: 2.5,
              ),
            ),
          )
        else
          ArchitecturalGlassCard(
            radius: layout.cardRadius,
            padding: EdgeInsets.zero,
            child: Column(
              children: filteredBalances.isEmpty
                  ? [
                      Padding(
                        padding: const EdgeInsets.all(20),
                        child: Text(
                          visibleBalances.isEmpty
                              ? 'No assets selected. Manage Coins (+) to show assets.'
                              : 'No assets match current filters.',
                          textAlign: TextAlign.center,
                          style: tokens.typography.body.copyWith(
                            color: tokens.textMuted,
                          ),
                        ),
                      ),
                    ]
                  : List.generate(filteredBalances.length, (i) {
                      final item = filteredBalances[i];
                      final isLast = i == filteredBalances.length - 1;
                      final spec = CanonicalAssetRegistry.resolve(
                        chainName: item.chainName,
                        symbol: item.symbol,
                      );
                      final col = spec.accentColor;
                      final receiveCode = _receiveChainCodeForAsset(item);
                      final isFav = _favoriteAssetIds.contains(item.assetId);
                      final unitPrice = _unitPriceForAsset(item, spec);
                      final changePct = _change24hForAsset(item, spec);
                      final changeUp = changePct >= 0;
                      final changeColor = changeUp
                          ? tokens.statusSuccessText
                          : tokens.statusDangerText;
                      final parsedBal = double.tryParse(item.balance.trim());
                      final effectivePrice = unitPrice ?? spec.referencePriceUsd;
                      final fiatValueUsd = (parsedBal != null && parsedBal >= 0)
                          ? parsedBal * effectivePrice
                          : 0.0;
                      final formattedFiat = _hideBalance
                          ? '••••'
                          : (parsedBal != null && effectivePrice > 0
                              ? PortfolioAnalyticsService.formatCurrencyFromUsd(
                                  fiatValueUsd,
                                  _displayCurrency,
                                  eqxPriceUsd: eqxPrice,
                                  eqxTicker: netConfig.symbol,
                                )
                              : (item.address.isEmpty
                                  ? 'Not configured'
                                  : item.status));

                      // Standard 4-Corner Asset Row
                      return Column(
                        children: [
                          InkWell(
                            key: ValueKey('asset-row-${item.assetId}'),
                            onTap: () => _openAssetDetailSheet(
                              item,
                              spec,
                              tokens,
                              netConfig,
                            ),
                            borderRadius:
                                BorderRadius.circular(layout.cardRadius),
                            child: Padding(
                              padding: EdgeInsets.symmetric(
                                horizontal: isExtension ? 10 : 14,
                                vertical: 12,
                              ),
                              child: Row(
                                children: [
                                  // Icon + Chain Badge overlay
                                  SizedBox(
                                    width: 42,
                                    height: 42,
                                    child: Stack(
                                      clipBehavior: Clip.none,
                                      children: [
                                        Container(
                                          width: 38,
                                          height: 38,
                                          decoration: BoxDecoration(
                                            shape: BoxShape.circle,
                                            color: col.withValues(alpha: 0.14),
                                            border: Border.all(
                                              color: col.withValues(alpha: 0.34),
                                            ),
                                          ),
                                          alignment: Alignment.center,
                                          child: Text(
                                            item.symbol.length > 4
                                                ? item.symbol.substring(0, 4)
                                                : item.symbol,
                                            style: TextStyle(
                                              color: col,
                                              fontSize: 9.5,
                                              fontWeight: FontWeight.w800,
                                            ),
                                          ),
                                        ),
                                        Positioned(
                                          right: -2,
                                          bottom: -2,
                                          child: Container(
                                            padding: const EdgeInsets.symmetric(
                                              horizontal: 4,
                                              vertical: 1,
                                            ),
                                            decoration: BoxDecoration(
                                              color: tokens.bgCanvas,
                                              borderRadius:
                                                  EquinoxRadii.borderPill,
                                              border: Border.all(
                                                color: col.withValues(
                                                  alpha: 0.55,
                                                ),
                                                width: 0.9,
                                              ),
                                            ),
                                            child: Text(
                                              spec.chainBadge.length > 4
                                                  ? spec.chainBadge
                                                      .substring(0, 3)
                                                      .toUpperCase()
                                                  : spec.chainBadge
                                                      .toUpperCase(),
                                              style: TextStyle(
                                                color: col,
                                                fontSize: 7,
                                                fontWeight: FontWeight.w900,
                                              ),
                                            ),
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                  SizedBox(width: isExtension ? 8 : 10),
                                  // Left Column: Top-Left (Name/Ticker + Badge + ★) & Bottom-Left (Live Price + 24h %)
                                  Expanded(
                                    flex: 3,
                                    child: Column(
                                      crossAxisAlignment:
                                          CrossAxisAlignment.start,
                                      children: [
                                        Row(
                                          children: [
                                            Flexible(
                                              child: Text(
                                                spec.titleWithSymbol(
                                                  item.symbol,
                                                ),
                                                maxLines: 1,
                                                overflow: TextOverflow.ellipsis,
                                                style: tokens.typography.label
                                                    .copyWith(
                                                  color: tokens.textPrimary,
                                                  fontSize: 13.5,
                                                  fontWeight: FontWeight.w700,
                                                ),
                                              ),
                                            ),
                                            const SizedBox(width: 4),
                                            InkWell(
                                              key: ValueKey(
                                                'favorite-star-${item.assetId}',
                                              ),
                                              borderRadius:
                                                  BorderRadius.circular(10),
                                              onTap: () => unawaited(
                                                _toggleFavoriteAsset(
                                                  item.assetId,
                                                ),
                                              ),
                                              child: Padding(
                                                padding:
                                                    const EdgeInsets.all(2),
                                                child: Icon(
                                                  isFav
                                                      ? Icons.star_rounded
                                                      : Icons
                                                          .star_border_rounded,
                                                  size: 15,
                                                  color: isFav
                                                      ? const Color(0xFFF5B731)
                                                      : tokens.textMuted,
                                                ),
                                              ),
                                            ),
                                          ],
                                        ),
                                        const SizedBox(height: 3),
                                        Row(
                                          children: [
                                            Flexible(
                                              child: Text(
                                                unitPrice != null
                                                    ? _formatSpotUnitPrice(
                                                        unitPrice,
                                                      )
                                                    : spec.nativeNetwork,
                                                maxLines: 1,
                                                overflow: TextOverflow.ellipsis,
                                                style: tokens
                                                    .typography.numericSmall
                                                    .copyWith(
                                                  color: tokens.textSecondary,
                                                  fontSize: 11,
                                                ),
                                              ),
                                            ),
                                            const SizedBox(width: 6),
                                            Flexible(
                                              flex: 0,
                                              child: FittedBox(
                                                fit: BoxFit.scaleDown,
                                                child: Text(
                                                  '${changeUp ? '+' : ''}${changePct.toStringAsFixed(2)}%',
                                                  maxLines: 1,
                                                  style: tokens
                                                      .typography.caption
                                                      .copyWith(
                                                    color: changeColor,
                                                    fontSize: 10.5,
                                                    fontWeight: FontWeight.w700,
                                                  ),
                                                ),
                                              ),
                                            ),
                                          ],
                                        ),
                                      ],
                                    ),
                                  ),
                                  SizedBox(width: isExtension ? 6 : 8),
                                  // Right Column: Top-Right (Holding Amount) & Bottom-Right (Fiat Value)
                                  Flexible(
                                    flex: 2,
                                    child: Column(
                                      crossAxisAlignment:
                                          CrossAxisAlignment.end,
                                      children: [
                                        Text(
                                          _hideBalance
                                              ? '••••'
                                              : '${item.balance} ${item.symbol}',
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: tokens.typography.numericMedium
                                              .copyWith(
                                            color: tokens.textPrimary,
                                            fontSize: 13,
                                            fontWeight: FontWeight.w700,
                                          ),
                                        ),
                                        const SizedBox(height: 3),
                                        Text(
                                          formattedFiat,
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: tokens.typography.caption
                                              .copyWith(
                                            color: tokens.textMuted,
                                            fontSize: 10.5,
                                            fontWeight: FontWeight.w600,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                  if (item.address.isNotEmpty) ...[
                                    SizedBox(width: isExtension ? 4 : 6),
                                    IconButton(
                                      key: ValueKey(
                                        'receive-qr-${item.chainName}',
                                      ),
                                      tooltip: 'Receive QR',
                                      visualDensity: VisualDensity.compact,
                                      padding: EdgeInsets.zero,
                                      constraints: const BoxConstraints(
                                        minWidth: 28,
                                        minHeight: 28,
                                      ),
                                      style: IconButton.styleFrom(
                                        tapTargetSize:
                                            MaterialTapTargetSize.shrinkWrap,
                                      ),
                                      onPressed: () =>
                                          _openReceiveSheet(receiveCode),
                                      icon: Icon(
                                        Icons.qr_code_2_rounded,
                                        size: 18,
                                        color: tokens.accentPrimary,
                                      ),
                                    ),
                                    IconButton(
                                      key: ValueKey(
                                        'copy-addr-${item.chainName}',
                                      ),
                                      tooltip: 'Copy Address',
                                      visualDensity: VisualDensity.compact,
                                      padding: EdgeInsets.zero,
                                      constraints: const BoxConstraints(
                                        minWidth: 26,
                                        minHeight: 26,
                                      ),
                                      style: IconButton.styleFrom(
                                        tapTargetSize:
                                            MaterialTapTargetSize.shrinkWrap,
                                      ),
                                      onPressed: () => _copy(
                                        '${item.chainName} Address',
                                        item.address,
                                      ),
                                      icon: Icon(
                                        Icons.copy_rounded,
                                        size: 15,
                                        color: tokens.textMuted,
                                      ),
                                    ),
                                  ],
                                ],
                              ),
                            ),
                          ),
                          if (!isLast)
                            Divider(
                              height: 1,
                              indent: 64,
                              endIndent: 15,
                              color: tokens.borderHairline,
                            ),
                        ],
                      );
                    }),
            ),
          ),
      ],
    );
  }
}

class _SparklinePainter extends CustomPainter {
  const _SparklinePainter({required this.points, required this.color});

  final List<double> points;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.length < 2 || size.width <= 0 || size.height <= 6) return;
    final minV = points.reduce(min);
    final maxV = points.reduce(max);
    final range = max(maxV - minV, 0.000001);
    final dx = size.width / (points.length - 1);

    final linePath = Path();
    final fillPath = Path();
    Offset? lastPoint;
    for (var i = 0; i < points.length; i++) {
      final x = i * dx;
      final norm = (points[i] - minV) / range;
      final y = size.height - 3 - norm * (size.height - 6);
      lastPoint = Offset(x, y);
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
            color.withValues(alpha: 0.34),
            color.withValues(alpha: 0.06),
            color.withValues(alpha: 0.0),
          ],
          stops: const [0.0, 0.7, 1.0],
        ).createShader(Offset.zero & size),
    );
    canvas.drawPath(
      linePath,
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.8
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );
    if (lastPoint != null) {
      canvas.drawCircle(
        lastPoint,
        3.6,
        Paint()..color = color.withValues(alpha: 0.28),
      );
      canvas.drawCircle(
        lastPoint,
        2.0,
        Paint()..color = color,
      );
    }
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
    final tokens = context.eqxTokens;
    return Semantics(
      button: true,
      label: 'Scam Shield: demo only; no safety check performed',
      child: Material(
        color: Colors.transparent,
        borderRadius: EquinoxRadii.borderPill,
        child: InkWell(
          onTap: onTap,
          borderRadius: EquinoxRadii.borderPill,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4.5),
            decoration: BoxDecoration(
              color: tokens.bgInputWell.withValues(alpha: 0.72),
              borderRadius: EquinoxRadii.borderPill,
              border: Border.all(
                color: tokens.borderHairline,
                width: tokens.borderWidthHairline,
              ),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  Icons.shield_outlined,
                  color: tokens.statusWarningText,
                  size: 12.5,
                ),
                const SizedBox(width: 4),
                Text(
                  'Shield: Demo',
                  style: tokens.typography.caption.copyWith(
                    color: tokens.textSecondary,
                    fontSize: 10,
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
    final tokens = context.eqxTokens;
    return ArchitecturalGlassCard(
      radius: EquinoxRadii.bentoSm,
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      onTap: onTap,
      child: SizedBox(
        width: 144,
        child: Row(
          children: [
            Container(
              width: 34,
              height: 34,
              decoration: BoxDecoration(
                color: accent.withValues(alpha: 0.14),
                borderRadius: EquinoxRadii.borderXs,
                border: Border.all(color: accent.withValues(alpha: 0.30)),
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
                    style: tokens.typography.label.copyWith(
                      color: tokens.textPrimary,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 2),
                  Text(
                    subtitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: tokens.typography.caption.copyWith(
                      color: tokens.textMuted,
                      fontSize: 10.5,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ManageCryptoSheet extends StatefulWidget {
  const _ManageCryptoSheet({
    required this.assets,
    required this.visibleAssetIds,
    required this.favoriteAssetIds,
    required this.onVisibilityChanged,
    required this.onFavoriteToggled,
  });

  final List<ChainBalance> assets;
  final Set<String> visibleAssetIds;
  final Set<String> favoriteAssetIds;
  final Future<void> Function(Set<String>) onVisibilityChanged;
  final Future<void> Function(String) onFavoriteToggled;

  @override
  State<_ManageCryptoSheet> createState() => _ManageCryptoSheetState();
}

class _ManageCryptoSheetState extends State<_ManageCryptoSheet> {
  final _searchController = TextEditingController();
  late Set<String> _visibleAssetIds;
  late Set<String> _favoriteAssetIds;
  String? _savingAssetId;

  @override
  void initState() {
    super.initState();
    _visibleAssetIds = Set<String>.from(widget.visibleAssetIds);
    _favoriteAssetIds = Set<String>.from(widget.favoriteAssetIds);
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

  Future<void> _toggleFav(ChainBalance asset) async {
    final next = Set<String>.from(_favoriteAssetIds);
    if (next.contains(asset.assetId)) {
      next.remove(asset.assetId);
    } else {
      next.add(asset.assetId);
    }
    setState(() => _favoriteAssetIds = next);
    await widget.onFavoriteToggled(asset.assetId);
  }

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    final query = _searchController.text.trim();
    final filteredAssets = widget.assets.where((asset) {
      final spec = CanonicalAssetRegistry.resolve(
        chainName: asset.chainName,
        symbol: asset.symbol,
      );
      return CanonicalAssetRegistry.matchesSearch(
        spec: spec,
        query: query,
        activeSymbol: asset.symbol,
      );
    }).toList();

    return Container(
      key: const ValueKey('manage-coins-sheet'),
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
                          'Manage Coins',
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: 17,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        SizedBox(height: 3),
                        Text(
                          'Toggle assets or pin favorites (★) in All Coins',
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
                key: const ValueKey('manage-coins-search'),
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
                          final spec = CanonicalAssetRegistry.resolve(
                            chainName: asset.chainName,
                            symbol: asset.symbol,
                          );
                          final isFav = _favoriteAssetIds.contains(asset.assetId);
                          return Material(
                            type: MaterialType.transparency,
                            child: ListTile(
                              contentPadding:
                                  const EdgeInsets.symmetric(horizontal: 2),
                              title: Text(
                                spec.titleWithSymbol(asset.symbol),
                                style: const TextStyle(
                                  color: Colors.white,
                                  fontWeight: FontWeight.w600,
                                  fontSize: 14,
                                ),
                              ),
                              subtitle: Text(
                                '${spec.nativeNetwork} · ${spec.defaultPair}',
                                style: const TextStyle(
                                  color: Color(0xFFA1A1AA),
                                  fontSize: 11,
                                ),
                              ),
                              trailing: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  IconButton(
                                    onPressed: () => unawaited(_toggleFav(asset)),
                                    icon: Icon(
                                      isFav
                                          ? Icons.star_rounded
                                          : Icons.star_border_rounded,
                                      color: isFav
                                          ? const Color(0xFFF5B731)
                                          : const Color(0xFF71717A),
                                    ),
                                  ),
                                  Switch.adaptive(
                                    value:
                                        _visibleAssetIds.contains(asset.assetId),
                                    onChanged: _savingAssetId != null
                                        ? null
                                        : (value) =>
                                            _setAssetVisibility(asset, value),
                                    activeTrackColor: palette.primary,
                                  ),
                                ],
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