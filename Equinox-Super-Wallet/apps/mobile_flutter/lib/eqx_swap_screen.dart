import 'dart:async';
import 'dart:typed_data';
import 'package:flutter/material.dart';
import 'package:forui/forui.dart';
import 'eqx_multichain_vault.dart';
import 'services/canonical_asset_registry.dart';
import 'services/equinox_dex_service.dart';
import 'services/equinox_intent_service.dart';
import 'services/equinox_rpc_service.dart';
import 'services/network_controller.dart';
import 'services/swap_aggregator_service.dart';
import 'services/swap_validation_service.dart';
import 'services/theme_controller.dart';
import 'widgets/network_switcher_pill.dart';
import 'widgets/swap/atomic_fee_split_bar.dart';
import 'widgets/swap/dex_fee_tiers_panel.dart';
import 'widgets/swap/dex_hooks_panel.dart';
import 'widgets/swap/dex_liquidity_panel.dart';
import 'widgets/swap/manage_liquidity_sheet.dart';

enum _SwapSection { swap, feeTiers, hooks, liquidity }

/// Full-featured Multi-Coin & Equinox DEX Swap module with Dynamic Fee Tiers,
/// Programmable Swap Hooks, and Liquidity Management.
class EqxSwapScreen extends StatefulWidget {
  const EqxSwapScreen({
    super.key,
    this.dexService,
    this.initialTraderAddress,
    this.initialFromSymbol,
    this.initialToSymbol,
    this.initialAmount,
    this.initialFeeTierBps,
    this.initialHookId,
    this.initialSectionIndex = 0,
    this.initialBalances,
    this.initialSigningSeed32,
    this.initialPriceImpactOverridePct,
  });

  final EquinoxDexService? dexService;
  final String? initialTraderAddress;
  final String? initialFromSymbol;
  final String? initialToSymbol;
  final String? initialAmount;
  final int? initialFeeTierBps;
  final String? initialHookId;
  final int initialSectionIndex;
  final Map<String, double>? initialBalances;
  final Uint8List? initialSigningSeed32;
  final double? initialPriceImpactOverridePct;

  @override
  State<EqxSwapScreen> createState() => _EqxSwapScreenState();
}

class _EqxSwapScreenState extends State<EqxSwapScreen> {
  SwapCoin _fromCoin = SwapAggregatorService.popularCoins[2]; // ETH
  SwapCoin _toCoin = SwapAggregatorService.popularCoins[0]; // EQX
  final TextEditingController _amountCtrl = TextEditingController(text: '1.0');
  final TextEditingController _customHookCtrl = TextEditingController();
  final TextEditingController _slippageCtrl = TextEditingController(text: '0.5');

  _SwapSection _section = _SwapSection.swap;
  SwapQuote? _quote;
  DexSwapQuote? _dexQuote;
  bool _loading = false;
  bool _dexBusy = false;
  bool _dexNodeLive = false;
  String? _error;
  Timer? _debounce;

  String _selectedPoolId = 'EQX_USDT';
  int _selectedFeeTierBps = 30;
  String _selectedHookId = 'standard';
  bool _autoSlippage = true;
  double _slippagePct = SwapValidationService.autoSlippagePct;
  String _traderAddress = '';
  Uint8List? _signingSeed32;
  late Map<String, double> _walletBalances;

  List<DexPoolInfo> _pools = const [];
  DexFeeTiersSnapshot? _feeSnapshot;
  DexHooksSnapshot? _hooksSnapshot;
  List<DexHookLog> _hookLogs = const [];

  EquinoxDexService get _dex =>
      widget.dexService ??
      EquinoxDexService(
        EquinoxRpcService(networkConfig: NetworkController.instance.config),
      );

  @override
  void initState() {
    super.initState();
    _traderAddress = widget.initialTraderAddress?.trim() ?? '';
    _signingSeed32 = widget.initialSigningSeed32;
    _walletBalances = Map<String, double>.from(
      widget.initialBalances ??
          const <String, double>{
            'EQX': 1000.0,
            'tEQX': 1000.0,
            'BTC': 0.25,
            'ETH': 2.5,
            'SOL': 20.0,
            'DOT': 150.0,
            'TON': 120.0,
            'USDT': 500.0,
            'tUSDT': 500.0,
            'USDC': 500.0,
            'ARB-USDT': 250.0,
            'BNB': 4.0,
          },
    );
    if (widget.initialSectionIndex >= 0 &&
        widget.initialSectionIndex < _SwapSection.values.length) {
      _section = _SwapSection.values[widget.initialSectionIndex];
    }
    _applyInitialParams();
    final pendingIntent = EquinoxIntentController.instance.consumeSwapPrefill();
    if (pendingIntent != null) {
      _applyParsedSwapIntent(pendingIntent, triggerFetch: false);
    }
    EquinoxIntentController.instance.addListener(_onSwapIntentQueued);
    NetworkController.instance.addListener(_onNetworkChanged);
    if (NetworkController.instance.backgroundPollingEnabled ||
        widget.dexService != null) {
      unawaited(_bootstrapDexAndQuote());
    } else {
      Future<void>.microtask(() {
        if (mounted) {
          unawaited(_fetchQuote());
        }
      });
    }
  }

  @override
  void didUpdateWidget(covariant EqxSwapScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final changed =
        widget.initialFromSymbol != oldWidget.initialFromSymbol ||
            widget.initialToSymbol != oldWidget.initialToSymbol ||
            widget.initialAmount != oldWidget.initialAmount ||
            widget.initialFeeTierBps != oldWidget.initialFeeTierBps ||
            widget.initialHookId != oldWidget.initialHookId;
    if (changed) {
      _applyInitialParams();
      _quote = null;
      _dexQuote = null;
      _error = null;
      Future<void>.microtask(() {
        if (mounted) {
          unawaited(_fetchQuote());
        }
      });
    }
  }

  @override
  void dispose() {
    EquinoxIntentController.instance.removeListener(_onSwapIntentQueued);
    NetworkController.instance.removeListener(_onNetworkChanged);
    _amountCtrl.dispose();
    _customHookCtrl.dispose();
    _slippageCtrl.dispose();
    _debounce?.cancel();
    _debounce = null;
    super.dispose();
  }

  void _applyInitialParams() {
    if (widget.initialFromSymbol != null &&
        widget.initialFromSymbol!.trim().isNotEmpty) {
      _fromCoin = _resolveCoin(widget.initialFromSymbol!);
    }
    if (widget.initialToSymbol != null &&
        widget.initialToSymbol!.trim().isNotEmpty) {
      _toCoin = _resolveCoin(widget.initialToSymbol!);
    }
    if (widget.initialAmount != null && widget.initialAmount!.trim().isNotEmpty) {
      _amountCtrl.text = widget.initialAmount!.trim();
    }
    if (widget.initialFeeTierBps != null) {
      _selectedFeeTierBps = widget.initialFeeTierBps!;
    }
    if (widget.initialHookId != null && widget.initialHookId!.trim().isNotEmpty) {
      _applyHookChoice(widget.initialHookId!.trim());
    }
  }

  void _onSwapIntentQueued() {
    if (!mounted) return;
    final intent = EquinoxIntentController.instance.consumeSwapPrefill();
    if (intent != null) {
      _applyParsedSwapIntent(intent, triggerFetch: true);
    }
  }

  void _applyParsedSwapIntent(
    EquinoxParsedIntent intent, {
    required bool triggerFetch,
  }) {
    setState(() {
      _section = _SwapSection.swap;
      if (intent.fromToken != null && intent.fromToken!.isNotEmpty) {
        _fromCoin = _resolveCoin(intent.fromToken!);
      }
      if (intent.toToken != null && intent.toToken!.isNotEmpty) {
        _toCoin = _resolveCoin(intent.toToken!);
      }
      if (intent.amountText.isNotEmpty) {
        _amountCtrl.text = intent.amountText;
      }
      if (intent.feeTierBps != null) {
        _selectedFeeTierBps = intent.feeTierBps!;
      }
      if (intent.hookId != null && intent.hookId!.isNotEmpty) {
        _applyHookChoice(intent.hookId!);
      }
      _quote = null;
      _dexQuote = null;
      _error = null;
    });
    if (triggerFetch) {
      unawaited(_refreshDexState().then((_) => _fetchQuote()));
    }
  }

  void _applyHookChoice(String hookId) {
    if (hookId == 'standard' ||
        hookId == 'anti_whale_2pct' ||
        hookId == 'auto_dca') {
      _selectedHookId = hookId;
    } else if (hookId.startsWith('@')) {
      _selectedHookId = '@handle';
      _customHookCtrl.text = hookId;
    } else {
      _selectedHookId = hookId;
    }
  }

  SwapCoin _resolveCoin(String rawSymbol) {
    final trimmed = rawSymbol.trim();
    if (trimmed.toLowerCase() == 'arbitrum usdt' ||
        trimmed.toUpperCase() == 'ARB-USDT' ||
        trimmed.toUpperCase() == 'USDT-ARB') {
      for (final c in _availableCoins()) {
        if (c.symbol == 'ARB-USDT') return c;
      }
    }
    if (trimmed.toLowerCase().contains('polka') ||
        trimmed.toUpperCase() == 'DOT') {
      return const SwapCoin(
        symbol: 'DOT',
        name: 'Polkadot',
        chainHint: 'DOT',
      );
    }
    final normalized = EquinoxParsedIntent.normalizeToken(rawSymbol);
    for (final c in _availableCoins()) {
      if (c.symbol.toLowerCase() == normalized.toLowerCase()) {
        return c;
      }
    }
    final canon = CanonicalAssetRegistry.resolve(symbol: normalized);
    return SwapCoin(
      symbol: normalized,
      name: normalized.startsWith('t')
          ? 'Testnet ${normalized.substring(1)}'
          : canon.displayName,
      chainHint: SwapAggregatorService.chainForSymbol(normalized),
    );
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    setState(() {
      _dexQuote = null;
      _quote = null;
    });
    if (NetworkController.instance.backgroundPollingEnabled ||
        widget.dexService != null) {
      unawaited(_bootstrapDexAndQuote());
    }
  }

  Future<void> _bootstrapDexAndQuote() async {
    await _resolveTraderAddress();
    await _refreshDexState();
    await _fetchQuote();
  }

  Future<void> _resolveTraderAddress() async {
    if (widget.initialTraderAddress != null &&
        widget.initialTraderAddress!.trim().isNotEmpty) {
      _traderAddress = widget.initialTraderAddress!.trim();
      return;
    }
    if (!EqxMultiChainVault.isUnlocked) return;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
        seed,
        networkConfig: NetworkController.instance.config,
      );
      if (mounted) {
        setState(() {
          _traderAddress = kp.address;
          _signingSeed32 ??= kp.seed32;
        });
      }
    } catch (_) {}
  }

  Future<void> _refreshDexState() async {
    final isTestnet = NetworkController.instance.config.isTestnet ||
        widget.dexService != null;
    if (!isTestnet) {
      if (mounted) {
        setState(() {
          _dexNodeLive = false;
          _pools = const [];
          _feeSnapshot = null;
          _hooksSnapshot = null;
          _hookLogs = const [];
        });
      }
      return;
    }

    try {
      final provider = _traderAddress.isEmpty ? null : _traderAddress;
      final pools = await _dex.listPools(provider: provider);
      final targetPoolId = pools.any((p) => p.poolId == _selectedPoolId)
          ? _selectedPoolId
          : (pools.isNotEmpty ? pools.first.poolId : _selectedPoolId);
      final feeSnap = await _dex.getFeeTiers(poolId: targetPoolId);
      final hookSnap = await _dex.listSwapHooks(poolId: targetPoolId);
      final logs = await _dex.getSwapHookLogs(poolId: targetPoolId, limit: 20);
      if (!mounted) return;
      setState(() {
        _dexNodeLive = true;
        _pools = pools;
        _selectedPoolId = targetPoolId;
        _feeSnapshot = feeSnap;
        _hooksSnapshot = hookSnap;
        _hookLogs = logs;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _dexNodeLive = false);
    }
  }

  DexPoolInfo? _matchingPoolForPair(String fromSym, String toSym) {
    final from = EquinoxParsedIntent.canonicalPoolSymbol(fromSym).toUpperCase();
    final to = EquinoxParsedIntent.canonicalPoolSymbol(toSym).toUpperCase();
    for (final p in _pools) {
      if ((p.tokenA == from && p.tokenB == to) ||
          (p.tokenA == to && p.tokenB == from)) {
        return p;
      }
    }
    return null;
  }

  String _effectiveHookId() {
    if (_selectedHookId == '@handle') {
      final custom = _customHookCtrl.text.trim();
      return custom.isEmpty ? 'standard' : custom;
    }
    return _selectedHookId;
  }

  void _onAmountChanged(String _) {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 500), _fetchQuote);
  }

  Future<void> _fetchQuote() async {
    if (!mounted) return;
    final validation = SwapValidationService.validateSwap(
      fromSymbol: _fromCoin.symbol,
      toSymbol: _toCoin.symbol,
      amountText: _amountCtrl.text,
      slippagePct: _slippagePct,
    );
    if (validation.isSameTokenPair) {
      setState(() {
        _quote = null;
        _dexQuote = null;
        _error = validation.errorMessage;
        _loading = false;
      });
      return;
    }
    final amount = double.tryParse(_amountCtrl.text.trim()) ?? 0;
    if (amount <= 0) {
      setState(() {
        _quote = null;
        _dexQuote = null;
        _error = null;
      });
      return;
    }
    setState(() {
      _loading = true;
      _error = null;
    });

    try {
      final matchedPool = _matchingPoolForPair(
        _fromCoin.symbol,
        _toCoin.symbol,
      );
      if (_dexNodeLive && matchedPool != null) {
        final atomicIn = EquinoxDexService.decimalToAtomic(
          amount.toStringAsFixed(8),
        );
        final poolInputToken =
            matchedPool.tokenA == _fromCoin.symbol.toUpperCase() ||
                    matchedPool.tokenB == _fromCoin.symbol.toUpperCase()
                ? _fromCoin.symbol.toUpperCase()
                : EquinoxParsedIntent.canonicalPoolSymbol(_fromCoin.symbol);
        final dexQ = await _dex.getDexQuote(
          poolId: matchedPool.poolId,
          inputToken: poolInputToken,
          amountInAtomic: atomicIn,
          feeTierBps: _selectedFeeTierBps,
          hookId: _effectiveHookId(),
          trader: _traderAddress.isEmpty ? null : _traderAddress,
        );
        if (!mounted) return;
        setState(() {
          _selectedPoolId = matchedPool.poolId;
          _dexQuote = dexQ;
          _quote = SwapQuote(
            provider: SwapProvider.equinoxDex,
            fromSymbol: _fromCoin.symbol,
            toSymbol: _toCoin.symbol,
            inputAmount: dexQ.amountInDouble,
            estimatedOutput: dexQ.estimatedOutputDouble,
            platformFeePct: dexQ.effectiveFeePct,
            platformFeeAmount: dexQ.totalFeeDouble,
            estimatedTime: '~5s',
            routeDescription:
                'Pool ${dexQ.poolId} • Hook ${dexQ.hookId} (${dexQ.effectiveFeeBps} bps)',
            isLive: true,
          );
          _loading = false;
        });
        return;
      }

      final q = await SwapAggregatorService.getQuote(
        fromSymbol: EquinoxParsedIntent.canonicalPoolSymbol(_fromCoin.symbol),
        toSymbol: EquinoxParsedIntent.canonicalPoolSymbol(_toCoin.symbol),
        amount: amount,
      );
      if (!mounted) return;
      setState(() {
        _dexQuote = null;
        _quote = SwapQuote(
          provider: q.provider,
          fromSymbol: _fromCoin.symbol,
          toSymbol: _toCoin.symbol,
          inputAmount: q.inputAmount,
          estimatedOutput: q.estimatedOutput,
          platformFeePct: q.platformFeePct,
          platformFeeAmount: q.platformFeeAmount,
          estimatedTime: q.estimatedTime,
          routeDescription: q.routeDescription,
          isLive: q.isLive,
        );
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _dexQuote = null;
        _error = e.toString();
        _loading = false;
      });
    }
  }

  Future<void> _executeDexSwap() async {
    final dexQ = _dexQuote;
    if (dexQ == null || !dexQ.allowed) return;

    setState(() => _dexBusy = true);
    try {
      final minOutNum =
          (dexQ.estimatedOutputAtomic.toDouble() * (1 - (_slippagePct / 100)))
              .floor();
      final minOut = minOutNum > 0 ? BigInt.from(minOutNum) : BigInt.one;
      final exec = await _dex.executeSwap(
        poolId: dexQ.poolId,
        inputToken: dexQ.inputToken,
        amountInAtomic: dexQ.amountInAtomic,
        minOutputAtomic: minOut,
        feeTierBps: _selectedFeeTierBps,
        hookId: _effectiveHookId(),
        trader: _traderAddress.isEmpty ? null : _traderAddress,
      );
      if (!mounted) return;
      await _refreshDexState();
      await _fetchQuote();
      NetworkController.instance.notifyBalanceUpdated();
      if (!mounted) return;
      _toast(
        'Swapped ${EquinoxDexService.formatAtomic(exec.quote.amountInAtomic)} ${exec.quote.inputToken} '
        '→ ${EquinoxDexService.formatAtomic(exec.quote.estimatedOutputAtomic)} ${exec.quote.outputToken} '
        '(${exec.quote.effectiveFeeBps} bps)',
      );
    } catch (e) {
      if (mounted) _toast('DEX swap failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _applyFeeTier({
    required String poolId,
    required String tier,
    required bool dynamicEnabled,
  }) async {
    setState(() => _dexBusy = true);
    try {
      await _dex.setPoolFeeTier(
        poolId: poolId,
        tier: tier,
        dynamicEnabled: dynamicEnabled,
      );
      if (mounted) {
        setState(() {
          _selectedFeeTierBps = tier == 'stable'
              ? 3
              : (tier == 'high_volatility' ? 90 : 30);
        });
      }
      await _refreshDexState();
      await _fetchQuote();
      NetworkController.instance.notifyBalanceUpdated();
      if (mounted) {
        _toast(
          'Updated $poolId fee tier to $tier (${dynamicEnabled ? "dynamic" : "static"})',
        );
      }
    } catch (e) {
      if (mounted) _toast('Fee tier update failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _registerHook({
    required String name,
    required String poolId,
    required String phase,
    required int priority,
    String? customHookId,
    required List<DexHookRuleSpec> rules,
  }) async {
    setState(() => _dexBusy = true);
    try {
      final created = await _dex.registerSwapHook(
        name: name,
        poolId: poolId,
        owner: _traderAddress.isEmpty ? null : _traderAddress,
        phase: phase,
        priority: priority,
        rules: rules,
        hookId: customHookId,
      );
      await _refreshDexState();
      if (mounted) {
        setState(() => _selectedHookId = created.hookId);
        await _fetchQuote();
        _toast('Registered hook ${created.hookId}');
      }
    } catch (e) {
      if (mounted) _toast('Register hook failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _toggleHook(String hookId, bool enabled) async {
    setState(() => _dexBusy = true);
    try {
      await _dex.setSwapHookEnabled(hookId: hookId, enabled: enabled);
      await _refreshDexState();
      await _fetchQuote();
      NetworkController.instance.notifyBalanceUpdated();
      if (mounted) {
        _toast('Hook $hookId ${enabled ? "enabled" : "disabled"}');
      }
    } catch (e) {
      if (mounted) _toast('Hook update failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _removeHook(String hookId) async {
    setState(() => _dexBusy = true);
    try {
      await _dex.removeSwapHook(hookId);
      if (_selectedHookId == hookId) {
        _selectedHookId = 'standard';
      }
      await _refreshDexState();
      await _fetchQuote();
      if (mounted) _toast('Removed hook $hookId');
    } catch (e) {
      if (mounted) _toast('Remove hook failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _createPool({
    required String tokenA,
    required String tokenB,
    required String tier,
    required bool dynamicEnabled,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
  }) async {
    setState(() => _dexBusy = true);
    try {
      final created = await _dex.createPool(
        tokenA: tokenA,
        tokenB: tokenB,
        tier: tier,
        dynamicEnabled: dynamicEnabled,
        amountAAtomic: amountAAtomic,
        amountBAtomic: amountBAtomic,
        provider: _traderAddress.isEmpty ? null : _traderAddress,
      );
      _selectedPoolId = created.poolId;
      await _refreshDexState();
      if (mounted) _toast('Created pool ${created.poolId}');
    } catch (e) {
      if (mounted) _toast('Create pool failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _addLiquidity({
    required String poolId,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
    int? lockUntilHeight,
  }) async {
    setState(() => _dexBusy = true);
    try {
      final res = await _dex.addLiquidity(
        poolId: poolId,
        provider: _traderAddress,
        amountAAtomic: amountAAtomic,
        amountBAtomic: amountBAtomic,
        lockUntilHeight: lockUntilHeight,
      );
      await _refreshDexState();
      await _fetchQuote();
      NetworkController.instance.notifyBalanceUpdated();
      if (mounted) {
        _toast(
          'Added liquidity to ${res.poolId} (+${res.mintedLpShares} LP shares)',
        );
      }
    } catch (e) {
      if (mounted) _toast('Add liquidity failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  Future<void> _removeLiquidity({
    required String poolId,
    required BigInt lpSharesAtomic,
  }) async {
    setState(() => _dexBusy = true);
    try {
      final res = await _dex.removeLiquidity(
        poolId: poolId,
        provider: _traderAddress,
        lpSharesAtomic: lpSharesAtomic,
      );
      await _refreshDexState();
      await _fetchQuote();
      NetworkController.instance.notifyBalanceUpdated();
      if (mounted) {
        _toast(
          'Withdrew ${EquinoxDexService.formatAtomic(res.withdrawnAAtomic)} / '
          '${EquinoxDexService.formatAtomic(res.withdrawnBAtomic)} from ${res.poolId}',
        );
      }
    } catch (e) {
      if (mounted) _toast('Remove liquidity failed: $e', err: true);
    } finally {
      if (mounted) setState(() => _dexBusy = false);
    }
  }

  void _toast(String msg, {bool err = false}) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        behavior: SnackBarBehavior.floating,
        backgroundColor: err ? const Color(0xFFF43F5E) : palette.primary,
        content: Text(
          msg,
          style: TextStyle(
            color: err ? Colors.white : palette.onPrimary,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  void _swapDirection() {
    setState(() {
      final tmp = _fromCoin;
      _fromCoin = _toCoin;
      _toCoin = tmp;
      _quote = null;
      _dexQuote = null;
    });
    _fetchQuote();
  }

  List<SwapCoin> _availableCoins() {
    final map = <String, SwapCoin>{
      for (final c in SwapAggregatorService.popularCoins) c.symbol: c,
    };
    for (final p in _pools) {
      map.putIfAbsent(
        p.tokenA,
        () => SwapCoin(symbol: p.tokenA, name: '${p.tokenA} Pool Token'),
      );
      map.putIfAbsent(
        p.tokenB,
        () => SwapCoin(symbol: p.tokenB, name: '${p.tokenB} Pool Token'),
      );
    }
    return map.values.toList();
  }

  void _selectCoin(bool isFrom) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<SwapCoin>(
      context: context,
      backgroundColor: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
        side: BorderSide(color: palette.border),
      ),
      builder: (_) => _CoinPickerSheet(
        palette: palette,
        coins: _availableCoins(),
        exclude: isFrom ? _toCoin : _fromCoin,
      ),
    ).then((coin) {
      if (coin != null && mounted) {
        setState(() {
          if (isFrom) {
            _fromCoin = coin;
          } else {
            _toCoin = coin;
          }
          _quote = null;
          _dexQuote = null;
        });
        _fetchQuote();
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        return FTheme(
          data: buildEqxForuiTheme(palette),
          child: ColoredBox(
            color: palette.background,
            child: Stack(
              children: [
                Positioned(
                  top: -90,
                  right: -70,
                  child: IgnorePointer(
                    child: Container(
                      width: 260,
                      height: 260,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: RadialGradient(
                          colors: [
                            palette.primary.withValues(alpha: 0.12),
                            Colors.transparent,
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                Positioned(
                  top: 220,
                  left: -100,
                  child: IgnorePointer(
                    child: Container(
                      width: 220,
                      height: 220,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: RadialGradient(
                          colors: [
                            palette.accent.withValues(alpha: 0.06),
                            Colors.transparent,
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 520),
                    child: ListView(
                      padding: const EdgeInsets.fromLTRB(20, 24, 20, 24),
                      children: [
                        ListenableBuilder(
                          listenable: NetworkController.instance,
                          builder: (_, __) =>
                              NetworkController.instance.config.isTestnet
                                  ? const Padding(
                                      padding: EdgeInsets.only(bottom: 14),
                                      child: TestnetModeBanner(),
                                    )
                                  : const SizedBox.shrink(),
                        ),
                        _buildHeaderCard(palette),
                        const SizedBox(height: 10),
                        _buildTopLiquidityActionBar(palette),
                        const SizedBox(height: 12),
                        _buildSectionTabs(palette),
                        const SizedBox(height: 14),
                        if (_section == _SwapSection.swap)
                          _buildSwapTab(palette)
                        else if (_section == _SwapSection.feeTiers)
                          DexFeeTiersPanel(
                            palette: palette,
                            pools: _pools,
                            selectedPoolId: _selectedPoolId,
                            feeSnapshot: _feeSnapshot,
                            nodeLive: _dexNodeLive,
                            busy: _dexBusy,
                            onSelectPool: (pid) {
                              setState(() => _selectedPoolId = pid);
                              unawaited(_refreshDexState());
                            },
                            onRefresh: () => unawaited(_refreshDexState()),
                            onApplyFeeTier: _applyFeeTier,
                          )
                        else if (_section == _SwapSection.hooks)
                          DexHooksPanel(
                            palette: palette,
                            pools: _pools,
                            selectedPoolId: _selectedPoolId,
                            activeHookId: _selectedHookId,
                            hooksSnapshot: _hooksSnapshot,
                            hookLogs: _hookLogs,
                            nodeLive: _dexNodeLive,
                            busy: _dexBusy,
                            onSelectPool: (pid) {
                              setState(() => _selectedPoolId = pid);
                              unawaited(_refreshDexState());
                            },
                            onSelectActiveHook: (hid) {
                              setState(() {
                                _selectedHookId = hid;
                                _section = _SwapSection.swap;
                              });
                              unawaited(_fetchQuote());
                            },
                            onRefresh: () => unawaited(_refreshDexState()),
                            onRegisterHook: _registerHook,
                            onToggleHook: _toggleHook,
                            onRemoveHook: _removeHook,
                          )
                        else
                          DexLiquidityPanel(
                            palette: palette,
                            pools: _pools,
                            selectedPoolId: _selectedPoolId,
                            providerAddress: _traderAddress,
                            nodeLive: _dexNodeLive,
                            busy: _dexBusy,
                            onSelectPool: (pid) {
                              setState(() => _selectedPoolId = pid);
                              unawaited(_refreshDexState());
                            },
                            onRefresh: () => unawaited(_refreshDexState()),
                            onCreatePool: _createPool,
                            onAddLiquidity: _addLiquidity,
                            onRemoveLiquidity: _removeLiquidity,
                          ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildHeaderCard(ThemePalette palette) {
    final badgeColor =
        _dexNodeLive ? const Color(0xFF00E599) : const Color(0xFFF5B731);
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: eqxElevatedCardDecoration(palette, radius: 20),
      child: Row(
        children: [
          Container(
            width: 42,
            height: 42,
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topLeft,
                end: Alignment.bottomRight,
                colors: [
                  palette.primary.withValues(alpha: 0.24),
                  palette.primary.withValues(alpha: 0.06),
                ],
              ),
              borderRadius: BorderRadius.circular(13),
              border: Border.all(
                color: palette.primary.withValues(alpha: 0.42),
              ),
              boxShadow: [
                BoxShadow(
                  color: palette.primary.withValues(alpha: 0.18),
                  blurRadius: 12,
                ),
              ],
            ),
            child: Icon(
              Icons.swap_horiz_rounded,
              color: palette.primary,
              size: 22,
            ),
          ),
          const SizedBox(width: 12),
          const Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Multi-Coin & DEX Swap',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 18,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.3,
                  ),
                ),
                SizedBox(height: 3),
                Text(
                  'Dynamic Fees • Programmable Hooks • AMM Pools',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(width: 8),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
            decoration: BoxDecoration(
              color: badgeColor.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(999),
              border: Border.all(color: badgeColor.withValues(alpha: 0.35)),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 6,
                  height: 6,
                  decoration: BoxDecoration(
                    color: badgeColor,
                    shape: BoxShape.circle,
                  ),
                ),
                const SizedBox(width: 6),
                Text(
                  _dexNodeLive ? 'DEX LIVE' : 'PREVIEW',
                  style: TextStyle(
                    color: badgeColor,
                    fontSize: 10,
                    fontWeight: FontWeight.w800,
                    letterSpacing: 0.5,
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Future<void> _openManageLiquiditySheet() async {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => ManageLiquiditySheet(
        palette: palette,
        dex: _dex,
        initialPoolId: _selectedPoolId,
        initialFeeTierBps: _selectedFeeTierBps,
        providerAddress: _traderAddress,
        pools: _pools,
        onPoolStateChanged: () async {
          await _refreshDexState();
          await _fetchQuote();
        },
      ),
    );
  }

  Widget _buildTopLiquidityActionBar(ThemePalette palette) {
    return Row(
      children: [
        Expanded(
          child: OutlinedButton.icon(
            key: const ValueKey('manage-liquidity-btn'),
            onPressed: _openManageLiquiditySheet,
            icon: Icon(
              Icons.water_drop_outlined,
              size: 16,
              color: palette.primary,
            ),
            label: Text(
              'Manage Liquidity',
              style: TextStyle(
                color: palette.primary,
                fontSize: 12.5,
                fontWeight: FontWeight.w700,
              ),
            ),
            style: OutlinedButton.styleFrom(
              backgroundColor: palette.primary.withValues(alpha: 0.08),
              side: BorderSide(color: palette.primary.withValues(alpha: 0.35)),
              padding: const EdgeInsets.symmetric(vertical: 11, horizontal: 14),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(14),
              ),
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildSectionTabs(ThemePalette palette) {
    final items = <(_SwapSection, String, IconData)>[
      (_SwapSection.swap, 'Swap', Icons.swap_horiz_rounded),
      (_SwapSection.feeTiers, 'Fee Tiers', Icons.tune_rounded),
      (_SwapSection.hooks, 'Hooks', Icons.webhook_rounded),
      (_SwapSection.liquidity, 'Liquidity', Icons.water_drop_rounded),
    ];
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: palette.border),
      ),
      child: Row(
        children: items.map((item) {
          final active = _section == item.$1;
          return Expanded(
            child: InkWell(
              borderRadius: BorderRadius.circular(10),
              onTap: () => setState(() => _section = item.$1),
              child: Container(
                padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 4),
                decoration: BoxDecoration(
                  color: active
                      ? palette.primary.withValues(alpha: 0.16)
                      : Colors.transparent,
                  borderRadius: BorderRadius.circular(10),
                  border: active
                      ? Border.all(
                          color: palette.primary.withValues(alpha: 0.45),
                        )
                      : null,
                ),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Icon(
                      item.$3,
                      size: 14,
                      color: active
                          ? palette.primary
                          : ThemePalette.disabledText,
                    ),
                    const SizedBox(width: 4),
                    Flexible(
                      child: Text(
                        item.$2,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: active
                              ? palette.primary
                              : ThemePalette.disabledText,
                          fontSize: 11.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          );
        }).toList(),
      ),
    );
  }

  double _availableBalanceFor(String symbol) {
    final direct = _walletBalances[symbol];
    if (direct != null) return direct;
    final upper = symbol.toUpperCase();
    for (final entry in _walletBalances.entries) {
      if (entry.key.toUpperCase() == upper) return entry.value;
    }
    final canon = CanonicalAssetRegistry.resolve(symbol: symbol);
    return _walletBalances[canon.symbol] ?? 100.0;
  }

  void _applyPercentageAmount(double pct) {
    final avail = _availableBalanceFor(_fromCoin.symbol);
    final val = avail * pct;
    final formatted = val <= 0
        ? '0'
        : val.toStringAsFixed(6).replaceFirst(RegExp(r'\.?0+$'), '');
    setState(() {
      _amountCtrl.text = formatted;
    });
    unawaited(_fetchQuote());
  }

  double _effectivePriceImpactPct() {
    if (widget.initialPriceImpactOverridePct != null) {
      return widget.initialPriceImpactOverridePct!;
    }
    if (_dexQuote != null) {
      return _dexQuote!.priceImpactPct;
    }
    final q = _quote;
    if (q == null || q.inputAmount <= 0) return 0.0;
    // Deterministic simulated impact estimate for preview routes when no live DEX quote exists.
    final fromSpec = CanonicalAssetRegistry.resolve(symbol: _fromCoin.symbol);
    final usdSize = q.inputAmount *
        (fromSpec.referencePriceUsd > 0 ? fromSpec.referencePriceUsd : 1.0);
    return (usdSize / 250000.0).clamp(0.02, 12.0);
  }

  Widget _buildSwapTab(ThemePalette palette) {
    final matchedPool = _matchingPoolForPair(_fromCoin.symbol, _toCoin.symbol);
    final sameTokenBlocked = SwapValidationService.isSameTokenPair(
      _fromCoin.symbol,
      _toCoin.symbol,
    );
    final validation = SwapValidationService.validateSwap(
      fromSymbol: _fromCoin.symbol,
      toSymbol: _toCoin.symbol,
      amountText: _amountCtrl.text,
      slippagePct: _slippagePct,
    );
    final isLiveDexSwap = !sameTokenBlocked &&
        validation.isValid &&
        _dexNodeLive &&
        matchedPool != null &&
        _dexQuote != null &&
        _quote?.isLive == true;
    final priceImpactPct = _effectivePriceImpactPct();
    final impactSeverity =
        SwapValidationService.classifyPriceImpact(priceImpactPct);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_dexNodeLive) _buildDexControlsBar(palette, matchedPool),
        if (sameTokenBlocked) ...[
          Container(
            key: const ValueKey('swap-same-token-error'),
            margin: const EdgeInsets.only(bottom: 12),
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
              color: const Color(0xFFFB7185).withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(14),
              border: Border.all(
                color: const Color(0xFFFB7185).withValues(alpha: 0.55),
              ),
            ),
            child: Row(
              children: [
                const Icon(
                  Icons.block_rounded,
                  color: Color(0xFFFB7185),
                  size: 16,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    validation.errorMessage ??
                        'Same-token pair blocked. Choose two different tokens.',
                    style: const TextStyle(
                      color: Color(0xFFFDA4AF),
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
        ClipRRect(
          borderRadius: BorderRadius.circular(22),
          child: Container(
            decoration: eqxElevatedCardDecoration(palette, radius: 22),
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _buildCoinCard(
                    palette: palette,
                    label: 'Sell',
                    coin: _fromCoin,
                    isFrom: true,
                    showInput: true,
                  ),
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 8),
                    child: Center(
                      child: EqxHoverSurface(
                        key: const ValueKey('swap-flip-btn'),
                        borderRadius: BorderRadius.circular(22),
                        onTap: _swapDirection,
                        builder: (context, hovered) => Container(
                          width: 42,
                          height: 42,
                          decoration: BoxDecoration(
                            gradient: LinearGradient(
                              begin: Alignment.topLeft,
                              end: Alignment.bottomRight,
                              colors: [
                                palette.raisedSurface,
                                palette.inputWell,
                              ],
                            ),
                            shape: BoxShape.circle,
                            border: Border.all(
                              color: palette.primary.withValues(
                                alpha: hovered ? 0.95 : 0.65,
                              ),
                              width: 1.5,
                            ),
                          ),
                          child: Icon(
                            Icons.swap_vert_rounded,
                            color: palette.primary,
                            size: 21,
                          ),
                        ),
                      ),
                    ),
                  ),
                  _buildCoinCard(
                    palette: palette,
                    label: 'Buy',
                    coin: _toCoin,
                    isFrom: false,
                    showInput: false,
                  ),
                ],
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
        _buildSlippagePanel(palette),
        const SizedBox(height: 12),
        _buildFeeTierAndHookPanel(palette),
        const SizedBox(height: 14),
        if (_loading)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 16),
            child: Center(
              child: SizedBox(
                width: 22,
                height: 22,
                child: CircularProgressIndicator(
                  strokeWidth: 2.5,
                  color: palette.primary,
                ),
              ),
            ),
          )
        else if (_error != null && !sameTokenBlocked)
          _buildInfoBox('Quote Error', _error!, Colors.redAccent)
        else if (_quote != null && !sameTokenBlocked) ...[
          if (impactSeverity != PriceImpactSeverity.normal) ...[
            _buildPriceImpactWarningBanner(priceImpactPct, impactSeverity),
            const SizedBox(height: 10),
          ],
          _buildQuoteCard(palette, _quote!, _dexQuote, priceImpactPct),
          const SizedBox(height: 10),
          _buildDefiAuthPreviewCard(palette, _quote!),
        ],
        const SizedBox(height: 12),
        if (!isLiveDexSwap) ...[
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
            decoration: BoxDecoration(
              color: const Color(0xFFF59E0B).withValues(alpha: 0.08),
              borderRadius: BorderRadius.circular(11),
              border: Border.all(
                color: const Color(0xFFF59E0B).withValues(alpha: 0.24),
              ),
            ),
            child: const Row(
              children: [
                Icon(
                  Icons.info_outline_rounded,
                  color: Color(0xFFF59E0B),
                  size: 15,
                ),
                SizedBox(width: 8),
                Expanded(
                  child: Text(
                    'Quote preview only. This screen cannot submit a swap; no funds have moved.',
                    style: TextStyle(
                      color: Color(0xFFFBBF24),
                      fontSize: 11.5,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 16),
        ],
        ElevatedButton(
          key: const ValueKey('swap-execute-btn'),
          onPressed: isLiveDexSwap && _dexQuote!.allowed && !_dexBusy
              ? _executeDexSwap
              : null,
          style: ButtonStyle(
            backgroundColor: WidgetStateProperty.resolveWith((states) {
              if (states.contains(WidgetState.disabled)) {
                return ThemePalette.disabledSurface;
              }
              return palette.primary;
            }),
            foregroundColor: WidgetStateProperty.resolveWith((states) {
              if (states.contains(WidgetState.disabled)) {
                return const Color(0xFFCBD5E1);
              }
              return palette.onPrimary;
            }),
            overlayColor: const WidgetStatePropertyAll(Colors.transparent),
            side: WidgetStateProperty.resolveWith((states) {
              if (states.contains(WidgetState.disabled)) {
                return const BorderSide(color: ThemePalette.disabledBorder);
              }
              return BorderSide.none;
            }),
            elevation: const WidgetStatePropertyAll(0),
            padding: const WidgetStatePropertyAll(
              EdgeInsets.symmetric(vertical: 16),
            ),
            shape: const WidgetStatePropertyAll(
              RoundedRectangleBorder(
                borderRadius: BorderRadius.all(Radius.circular(14)),
              ),
            ),
          ),
          child: Text(
            sameTokenBlocked
                ? 'Blocked: Same-Token Pair'
                : isLiveDexSwap
                    ? (_dexBusy
                        ? 'Executing DEX Swap...'
                        : !_dexQuote!.allowed
                            ? 'Blocked by Hook / Circuit Breaker'
                            : 'Execute DEX Swap')
                    : (_quote != null && !_loading
                        ? 'Swap unavailable — preview only'
                        : 'Enter Amount to Get Quote'),
            style: TextStyle(
              color: isLiveDexSwap && _dexQuote!.allowed
                  ? palette.onPrimary
                  : const Color(0xFFCBD5E1),
              fontWeight: FontWeight.w700,
              fontSize: 14.5,
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildPriceImpactWarningBanner(
    double pct,
    PriceImpactSeverity severity,
  ) {
    final isCritical = severity == PriceImpactSeverity.critical;
    final col = isCritical ? const Color(0xFFFB7185) : const Color(0xFFF59E0B);
    return Container(
      key: ValueKey(
        isCritical
            ? 'swap-price-impact-critical'
            : 'swap-price-impact-warning',
      ),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
      decoration: BoxDecoration(
        color: col.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: col.withValues(alpha: 0.5)),
      ),
      child: Row(
        children: [
          Icon(
            isCritical ? Icons.dangerous_outlined : Icons.warning_amber_rounded,
            color: col,
            size: 16,
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              isCritical
                  ? 'Critical Price Impact (${pct.toStringAsFixed(2)}% > 5%): High slippage risk on current liquidity.'
                  : 'Elevated Price Impact (${pct.toStringAsFixed(2)}% > 3%): Review minimum received before confirming.',
              style: TextStyle(
                color: col,
                fontSize: 11.5,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildSlippagePanel(ThemePalette palette) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: eqxElevatedCardDecoration(palette, radius: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              const Expanded(
                child: Text(
                  'Slippage Tolerance',
                  style: TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.all(2),
                decoration: BoxDecoration(
                  color: palette.inputWell,
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: palette.border),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    InkWell(
                      key: const ValueKey('swap-slippage-auto'),
                      borderRadius: BorderRadius.circular(8),
                      onTap: () {
                        setState(() {
                          _autoSlippage = true;
                          _slippagePct = SwapValidationService.autoSlippagePct;
                          _slippageCtrl.text =
                              _slippagePct.toStringAsFixed(1);
                        });
                      },
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: _autoSlippage
                              ? palette.primary
                              : Colors.transparent,
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: Text(
                          'Auto (0.5%)',
                          style: TextStyle(
                            color: _autoSlippage
                                ? palette.onPrimary
                                : Colors.white70,
                            fontSize: 10.5,
                            fontWeight: FontWeight.w800,
                          ),
                        ),
                      ),
                    ),
                    InkWell(
                      key: const ValueKey('swap-slippage-manual'),
                      borderRadius: BorderRadius.circular(8),
                      onTap: () {
                        setState(() {
                          _autoSlippage = false;
                          _slippageCtrl.text =
                              _slippagePct.toStringAsFixed(1);
                        });
                      },
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: !_autoSlippage
                              ? palette.primary
                              : Colors.transparent,
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: Text(
                          'Manual',
                          style: TextStyle(
                            color: !_autoSlippage
                                ? palette.onPrimary
                                : Colors.white70,
                            fontSize: 10.5,
                            fontWeight: FontWeight.w800,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
          if (!_autoSlippage) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                for (final preset in const [0.1, 0.5, 1.0, 3.0])
                  ChoiceChip(
                    key: ValueKey('swap-slippage-preset-${preset.toStringAsFixed(1)}'),
                    label: Text('${preset.toStringAsFixed(1)}%'),
                    selected: (_slippagePct - preset).abs() < 0.001,
                    showCheckmark: false,
                    selectedColor: palette.primary.withValues(alpha: 0.18),
                    backgroundColor: palette.inputWell,
                    labelStyle: TextStyle(
                      color: (_slippagePct - preset).abs() < 0.001
                          ? palette.primary
                          : Colors.white70,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w700,
                    ),
                    side: BorderSide(
                      color: (_slippagePct - preset).abs() < 0.001
                          ? palette.primary
                          : palette.border,
                    ),
                    materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    onSelected: (_) {
                      setState(() {
                        _slippagePct = preset;
                        _slippageCtrl.text = preset.toStringAsFixed(1);
                      });
                    },
                  ),
                SizedBox(
                  width: 74,
                  child: TextField(
                    key: const ValueKey('swap-slippage-custom-input'),
                    controller: _slippageCtrl,
                    keyboardType:
                        const TextInputType.numberWithOptions(decimal: true),
                    onChanged: (raw) {
                      final parsed = double.tryParse(raw.trim());
                      if (parsed != null &&
                          parsed >= SwapValidationService.minSlippagePct &&
                          parsed <= SwapValidationService.maxSlippagePct) {
                        setState(() => _slippagePct = parsed);
                      }
                    },
                    textAlign: TextAlign.right,
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 11.5,
                      fontFamily: 'monospace',
                    ),
                    decoration: InputDecoration(
                      isDense: true,
                      filled: true,
                      fillColor: palette.inputWell,
                      suffixText: '%',
                      contentPadding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 7,
                      ),
                      border: OutlineInputBorder(
                        borderRadius: BorderRadius.circular(8),
                        borderSide: BorderSide(color: palette.border),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildDefiAuthPreviewCard(ThemePalette palette, SwapQuote q) {
    final chainId = NetworkController.instance.config.chainId;
    final minOut = SwapValidationService.computeMinimumReceived(
      q.estimatedOutput,
      _slippagePct,
    );
    final auth = SwapValidationService.buildDefiAuthPreview(
      chainId: chainId,
      fromSymbol: _fromCoin.symbol,
      toSymbol: _toCoin.symbol,
      amountIn: q.inputAmount,
      minOutput: minOut,
      slippagePct: _slippagePct,
      hookId: _effectiveHookId(),
      signerAddress: _traderAddress,
      signingSeed32: _signingSeed32,
    );
    final badgeColor =
        auth.isSignedWithVaultKey ? palette.primary : const Color(0xFFF59E0B);

    return Container(
      key: const ValueKey('swap-defi-auth-preview'),
      padding: const EdgeInsets.all(14),
      decoration: eqxElevatedCardDecoration(palette, radius: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                Icons.verified_user_outlined,
                size: 15,
                color: badgeColor,
              ),
              const SizedBox(width: 6),
              const Expanded(
                child: Text(
                  'Ed25519 Signed Authorization',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                decoration: BoxDecoration(
                  color: badgeColor.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: badgeColor.withValues(alpha: 0.45),
                  ),
                ),
                child: Text(
                  SwapValidationService.defiAuthDomain,
                  style: TextStyle(
                    color: badgeColor,
                    fontSize: 9.5,
                    fontWeight: FontWeight.w800,
                    fontFamily: 'monospace',
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          _quoteRow(
            'Signer',
            auth.signerAddress.isEmpty ? 'Preview Signer' : auth.signerAddress,
          ),
          const SizedBox(height: 4),
          _quoteRow(
            'Digest (SHA-256)',
            '${auth.payloadSha256Hex.substring(0, 16)}…',
          ),
          const SizedBox(height: 4),
          _quoteRow(
            auth.isSignedWithVaultKey
                ? 'Ed25519 Signature'
                : 'Signature Preview',
            auth.shortSignature,
          ),
        ],
      ),
    );
  }

  String _hookDisplayLabel(String hookId) {
    switch (hookId) {
      case 'standard':
        return 'Standard';
      case 'anti_whale_2pct':
        return 'Anti-Whale (2% Cap)';
      case 'auto_dca':
        return 'Auto-DCA';
      default:
        return hookId;
    }
  }

  Widget _buildFeeTierAndHookPanel(ThemePalette palette) {
    const tiers = <(int, String)>[
      (3, '0.03% Stable'),
      (30, '0.30% Standard'),
      (90, '0.90% Volatile'),
    ];
    const hooks = <(String, String)>[
      ('standard', 'Standard'),
      ('anti_whale_2pct', 'Anti-Whale (2% Cap)'),
      ('auto_dca', 'Auto-DCA'),
    ];
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: eqxElevatedCardDecoration(palette, radius: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Text(
                'Dynamic Fee Tier',
                style: TextStyle(
                  color: ThemePalette.disabledText,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              Text(
                '$_selectedFeeTierBps bps',
                style: TextStyle(
                  color: palette.primary,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w800,
                  fontFamily: 'monospace',
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              for (var i = 0; i < tiers.length; i++) ...[
                if (i > 0) const SizedBox(width: 8),
                Expanded(
                  child: ChoiceChip(
                    label: Center(
                      child: Text(
                        tiers[i].$2,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    selected: _selectedFeeTierBps == tiers[i].$1,
                    showCheckmark: false,
                    selectedColor: palette.primary.withValues(alpha: 0.18),
                    backgroundColor: palette.inputWell,
                    labelStyle: TextStyle(
                      color: _selectedFeeTierBps == tiers[i].$1
                          ? palette.primary
                          : Colors.white70,
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                    ),
                    side: BorderSide(
                      color: _selectedFeeTierBps == tiers[i].$1
                          ? palette.primary
                          : palette.border,
                    ),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 4,
                      vertical: 6,
                    ),
                    onSelected: (_) {
                      setState(() => _selectedFeeTierBps = tiers[i].$1);
                      unawaited(_fetchQuote());
                    },
                  ),
                ),
              ],
            ],
          ),
          const SizedBox(height: 12),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Text(
                'Add a Hook',
                style: TextStyle(
                  color: ThemePalette.disabledText,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              Text(
                _hookDisplayLabel(_effectiveHookId()),
                style: TextStyle(
                  color: palette.accent,
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final h in hooks)
                ChoiceChip(
                  label: Text(h.$2),
                  selected: _selectedHookId == h.$1,
                  showCheckmark: false,
                  selectedColor: palette.accent.withValues(alpha: 0.2),
                  backgroundColor: palette.inputWell,
                  labelStyle: TextStyle(
                    color: _selectedHookId == h.$1
                        ? const Color(0xFFC4B5FD)
                        : Colors.white70,
                    fontSize: 11,
                    fontWeight: FontWeight.w700,
                  ),
                  side: BorderSide(
                    color: _selectedHookId == h.$1
                        ? palette.accent
                        : palette.border,
                  ),
                  onSelected: (_) {
                    setState(() => _selectedHookId = h.$1);
                    unawaited(_fetchQuote());
                  },
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildDexControlsBar(ThemePalette palette, DexPoolInfo? matchedPool) {
    final hookChoices = <String>[
      'standard',
      'anti_whale_2pct',
      'auto_dca',
      if (_hooksSnapshot != null)
        for (final h in _hooksSnapshot!.hooks)
          if (h.enabled && !const {'standard', 'anti_whale_2pct', 'auto_dca'}.contains(h.hookId))
            h.hookId,
      '@handle',
    ];
    final currentHook = hookChoices.contains(_selectedHookId)
        ? _selectedHookId
        : 'standard';

    return Container(
      margin: const EdgeInsets.only(bottom: 12),
      padding: const EdgeInsets.all(12),
      decoration: eqxElevatedCardDecoration(palette, radius: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (matchedPool != null)
                      ActionChip(
                        avatar: Icon(
                          Icons.tune_rounded,
                          size: 14,
                          color: palette.primary,
                        ),
                        label: Text(
                          '${matchedPool.poolId} • ${matchedPool.feeTier.effectiveFeeBps} bps '
                          '(${matchedPool.feeTier.mode})',
                          style: TextStyle(
                            color: palette.primary,
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        backgroundColor:
                            palette.primary.withValues(alpha: 0.12),
                        side: BorderSide(
                          color: palette.primary.withValues(alpha: 0.35),
                        ),
                        onPressed: () =>
                            setState(() => _section = _SwapSection.feeTiers),
                      )
                    else if (_pools.isNotEmpty)
                      ActionChip(
                        label: Text(
                          'Use ${_pools.first.tokenA}/${_pools.first.tokenB} DEX Pool',
                          style: TextStyle(
                            color: palette.primary,
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        backgroundColor:
                            palette.primary.withValues(alpha: 0.12),
                        side: BorderSide(
                          color: palette.primary.withValues(alpha: 0.35),
                        ),
                        onPressed: () {
                          final p = _pools.first;
                          setState(() {
                            _fromCoin = SwapCoin(
                              symbol: p.tokenA,
                              name: '${p.tokenA} Pool Token',
                            );
                            _toCoin = SwapCoin(
                              symbol: p.tokenB,
                              name: '${p.tokenB} Pool Token',
                            );
                          });
                          _fetchQuote();
                        },
                      ),
                  ],
                ),
              ),
              DropdownButton<double>(
                value: _slippagePct,
                dropdownColor: palette.raisedSurface,
                underline: const SizedBox.shrink(),
                style: const TextStyle(
                  color: Colors.white70,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w700,
                ),
                items: const [0.5, 1.0, 2.0, 5.0]
                    .map(
                      (s) => DropdownMenuItem(
                        value: s,
                        child: Text('Slippage ${s.toStringAsFixed(1)}%'),
                      ),
                    )
                    .toList(),
                onChanged: (v) {
                  if (v != null) setState(() => _slippagePct = v);
                },
              ),
            ],
          ),
          const SizedBox(height: 8),
          DropdownButtonFormField<String>(
            key: ValueKey('swap-hook-$currentHook'),
            initialValue: currentHook,
            dropdownColor: palette.raisedSurface,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
            ),
            decoration: InputDecoration(
              labelText: 'Programmable Hook',
              isDense: true,
              filled: true,
              fillColor: palette.inputWell,
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(10),
                borderSide: BorderSide(color: palette.border),
              ),
            ),
            items: hookChoices
                .map(
                  (id) => DropdownMenuItem(
                    value: id,
                    child: Text(
                      id == '@handle' ? 'Custom @handle.eqx Hook' : id,
                    ),
                  ),
                )
                .toList(),
            onChanged: (val) {
              if (val != null) {
                setState(() => _selectedHookId = val);
                _fetchQuote();
              }
            },
          ),
          if (_selectedHookId == '@handle') ...[
            const SizedBox(height: 8),
            TextField(
              controller: _customHookCtrl,
              onChanged: (_) => _onAmountChanged(''),
              style: const TextStyle(color: Colors.white, fontSize: 12.5),
              decoration: const InputDecoration(
                isDense: true,
                labelText: 'Custom Handle',
                hintText: '@builder.eqx',
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildCoinCard({
    required ThemePalette palette,
    required String label,
    required SwapCoin coin,
    required bool isFrom,
    required bool showInput,
  }) {
    final spec = CanonicalAssetRegistry.resolve(symbol: coin.symbol);
    final cColor = spec.accentColor;
    final availBal = _availableBalanceFor(coin.symbol);
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    label,
                    style: const TextStyle(
                      color: Color(0xFF94A3B8),
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Text(
                    'Bal: ${availBal.toStringAsFixed(4)}',
                    style: const TextStyle(
                      color: Color(0xFF64748B),
                      fontSize: 10.5,
                      fontFamily: 'monospace',
                    ),
                  ),
                ],
              ),
              Flexible(
                child: Text(
                  '${spec.titleWithSymbol(coin.symbol)} • ${spec.nativeNetwork}',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Color(0xFF64748B),
                    fontSize: 10.5,
                  ),
                ),
              ),
            ],
          ),
          if (isFrom) ...[
            const SizedBox(height: 8),
            Row(
              children: [
                for (final pct in const [
                  ('25%', 0.25),
                  ('50%', 0.50),
                  ('75%', 0.75),
                  ('MAX', 1.0),
                ]) ...[
                  if (pct.$1 != '25%') const SizedBox(width: 6),
                  Expanded(
                    child: InkWell(
                      key: ValueKey('swap-pct-${pct.$1}'),
                      borderRadius: BorderRadius.circular(8),
                      onTap: () => _applyPercentageAmount(pct.$2),
                      child: Container(
                        padding: const EdgeInsets.symmetric(vertical: 4.5),
                        alignment: Alignment.center,
                        decoration: BoxDecoration(
                          color: palette.surface,
                          borderRadius: BorderRadius.circular(8),
                          border: Border.all(color: palette.border),
                        ),
                        child: Text(
                          pct.$1,
                          style: TextStyle(
                            color: pct.$1 == 'MAX'
                                ? palette.primary
                                : Colors.white70,
                            fontSize: 10.5,
                            fontWeight: FontWeight.w800,
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ],
          const SizedBox(height: 10),
          Row(
            children: [
              EqxHoverSurface(
                borderRadius: BorderRadius.circular(14),
                onTap: () => _selectCoin(isFrom),
                builder: (context, hovered) => Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 11, vertical: 8),
                  decoration: BoxDecoration(
                    color: hovered ? palette.raisedSurface : palette.surface,
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(
                      color: hovered
                          ? Colors.white.withValues(alpha: 0.18)
                          : palette.border,
                    ),
                  ),
                  child: Row(
                    children: [
                      Container(
                        width: 28,
                        height: 28,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          color: cColor.withValues(alpha: 0.18),
                          border: Border.all(
                            color: cColor.withValues(alpha: 0.45),
                          ),
                        ),
                        alignment: Alignment.center,
                        child: Text(
                          coin.symbol.length > 3
                              ? coin.symbol.substring(0, 3)
                              : coin.symbol,
                          style: TextStyle(
                            color: cColor,
                            fontSize: 9,
                            fontWeight: FontWeight.w900,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        coin.symbol,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 15.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(width: 4),
                      const Icon(
                        Icons.keyboard_arrow_down_rounded,
                        color: Colors.white54,
                        size: 18,
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: showInput
                    ? TextField(
                        controller: _amountCtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                          decimal: true,
                        ),
                        onChanged: _onAmountChanged,
                        textAlign: TextAlign.right,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                        decoration: InputDecoration(
                          filled: false,
                          border: InputBorder.none,
                          enabledBorder: InputBorder.none,
                          focusedBorder: UnderlineInputBorder(
                            borderSide: BorderSide(
                              color: palette.primary,
                              width: 1.5,
                            ),
                          ),
                          contentPadding: EdgeInsets.zero,
                          hintText: '0.0',
                          hintStyle: const TextStyle(
                            color: Colors.white24,
                            fontSize: 22,
                          ),
                        ),
                      )
                    : Text(
                        _quote != null
                            ? _quote!.estimatedOutput.toStringAsFixed(6)
                            : '—',
                        textAlign: TextAlign.right,
                        style: TextStyle(
                          color: _quote != null
                              ? palette.primary
                              : Colors.white24,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildQuoteCard(
    ThemePalette palette,
    SwapQuote q,
    DexSwapQuote? dexQ,
    double priceImpactPct,
  ) {
    final pColor = _providerColor(q.provider);
    final activeHookLabel = _hookDisplayLabel(dexQ?.hookId ?? _effectiveHookId());
    final fromSpec = CanonicalAssetRegistry.resolve(symbol: _fromCoin.symbol);
    final toSpec = CanonicalAssetRegistry.resolve(symbol: _toCoin.symbol);
    final minReceived = SwapValidationService.computeMinimumReceived(
      q.estimatedOutput,
      _slippagePct,
    );
    final impactSeverity =
        SwapValidationService.classifyPriceImpact(priceImpactPct);
    final impactColor = impactSeverity == PriceImpactSeverity.critical
        ? const Color(0xFFFB7185)
        : impactSeverity == PriceImpactSeverity.warning
            ? const Color(0xFFF59E0B)
            : const Color(0xFF34D399);
    final isCrossChain = dexQ == null &&
        SwapAggregatorService.isCrossChainPair(_fromCoin, _toCoin);
    final double builderCrossFeeAmt =
        q.inputAmount * SwapAggregatorService.crossChainBuilderFeePct;
    final double protocolCrossFeeAmt =
        q.inputAmount * SwapAggregatorService.crossChainProtocolFeePct;
    final double lpShareAmt = dexQ != null
        ? dexQ.lpFeeAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx
        : q.platformFeeAmount * 0.50;
    final double builderShareAmt = dexQ != null
        ? dexQ.builderFeeAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx
        : q.platformFeeAmount * 0.3333;
    final double protocolShareAmt = dexQ != null
        ? dexQ.founderFeeAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx
        : (q.platformFeeAmount - lpShareAmt - builderShareAmt).clamp(0, double.infinity);

    return Container(
      padding: const EdgeInsets.all(16),
      decoration: eqxElevatedCardDecoration(palette, radius: 18),
      child: Column(
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Expanded(
                child: Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (isCrossChain)
                      Container(
                        key: const ValueKey('cross-chain-intent-badge'),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: const Color(0xFF38BDF8).withValues(alpha: 0.14),
                          borderRadius: BorderRadius.circular(999),
                          border: Border.all(
                            color: const Color(0xFF38BDF8).withValues(alpha: 0.45),
                          ),
                        ),
                        child: const Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              Icons.bolt_rounded,
                              size: 13,
                              color: Color(0xFF38BDF8),
                            ),
                            SizedBox(width: 4),
                            Text(
                              'Cross-Chain Intent Route',
                              style: TextStyle(
                                color: Color(0xFF38BDF8),
                                fontSize: 10.5,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ],
                        ),
                      ),
                    Container(
                      padding:
                          const EdgeInsets.symmetric(horizontal: 9, vertical: 4),
                      decoration: BoxDecoration(
                        color: pColor.withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(999),
                        border: Border.all(
                          color: pColor.withValues(alpha: 0.45),
                        ),
                      ),
                      child: Text(
                        q.providerLabel,
                        style: TextStyle(
                          color: pColor,
                          fontSize: 11,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                    Container(
                      key: const ValueKey('active-hook-badge'),
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                      decoration: BoxDecoration(
                        color: palette.accent.withValues(alpha: 0.16),
                        borderRadius: BorderRadius.circular(999),
                        border: Border.all(
                          color: palette.accent.withValues(alpha: 0.45),
                        ),
                      ),
                      child: Text(
                        'Hook: $activeHookLabel',
                        style: const TextStyle(
                          color: Color(0xFFC4B5FD),
                          fontSize: 10.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                    if (q.isLive)
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 7,
                          vertical: 3,
                        ),
                        decoration: BoxDecoration(
                          color: const Color(0xFF00E599).withValues(alpha: 0.14),
                          borderRadius: BorderRadius.circular(999),
                        ),
                        child: const Text(
                          'Live quote',
                          style: TextStyle(
                            color: Color(0xFF00E599),
                            fontSize: 9.5,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              Text(
                isCrossChain ? '~15s' : q.estimatedTime,
                style: const TextStyle(
                  color: Color(0xFFCBD5E1),
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                  fontFamily: 'monospace',
                ),
              ),
            ],
          ),
          if (dexQ != null && !dexQ.allowed && dexQ.revertReason != null) ...[
            const SizedBox(height: 10),
            _buildInfoBox(
              'Hook / Circuit Breaker Guard',
              dexQ.revertReason!,
              const Color(0xFFF43F5E),
            ),
          ] else if (q.isLive && dexQ == null) ...[
            const SizedBox(height: 8),
            const Align(
              alignment: Alignment.centerLeft,
              child: Text(
                'Live provider estimate only — no swap has been submitted.',
                style: TextStyle(color: Color(0xFFF59E0B), fontSize: 11),
              ),
            ),
          ],
          const SizedBox(height: 12),
          Divider(height: 1, color: palette.border),
          const SizedBox(height: 12),
          _quoteRow(
            'Rate',
            '1 ${q.fromSymbol} ≈ ${(q.estimatedOutput / q.inputAmount).toStringAsFixed(6)} ${q.toSymbol}',
          ),
          const SizedBox(height: 8),
          if (isCrossChain) ...[
            _quoteRow(
              'Gas Abstraction',
              'Paid in ${q.fromSymbol} (no separate gas coin)',
            ),
            const SizedBox(height: 8),
            _quoteRow(
              'Intent Fee (0.10% + 0.05%)',
              '0.15% (${(builderCrossFeeAmt + protocolCrossFeeAmt).toStringAsFixed(6)} ${q.fromSymbol})',
            ),
            const SizedBox(height: 8),
            Container(
              key: const ValueKey('cross-chain-fee-breakdown'),
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: palette.inputWell,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: palette.border),
              ),
              child: Column(
                children: [
                  Row(
                    key: const ValueKey('gas-abstraction-row'),
                    children: [
                      const Icon(
                        Icons.local_gas_station_rounded,
                        size: 14,
                        color: Color(0xFF00E599),
                      ),
                      const SizedBox(width: 6),
                      const Expanded(
                        child: Text(
                          'Gas Abstraction Enabled',
                          style: TextStyle(
                            color: Color(0xFF00E599),
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                      Text(
                        '${SwapAggregatorService.chainForSymbol(q.fromSymbol)} → ${SwapAggregatorService.chainForSymbol(q.toSymbol)} • ~15s',
                        style: const TextStyle(
                          color: Color(0xFFCBD5E1),
                          fontSize: 10.5,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  _quoteRow(
                    '0.10% Builder Fee',
                    '${builderCrossFeeAmt.toStringAsFixed(6)} ${q.fromSymbol}',
                  ),
                  const SizedBox(height: 4),
                  _quoteRow(
                    '0.05% Protocol Fee',
                    '${protocolCrossFeeAmt.toStringAsFixed(6)} ${q.fromSymbol}',
                  ),
                ],
              ),
            ),
          ] else ...[
            _quoteRow(
              dexQ != null
                  ? 'Total Fee (${dexQ.effectiveFeeBps} bps)'
                  : (q.platformFeePct > 0
                      ? 'Configured fee estimate'
                      : 'Provider fee'),
              dexQ != null && (q.fromSymbol == 'EQX' || q.fromSymbol == 'tEQX')
                  ? '${q.platformFeePct.toStringAsFixed(2)}% (${EquinoxRpcService.formatDualEqxEqi(dexQ.totalFeeAtomic, isTestnet: q.fromSymbol == 'tEQX' || NetworkController.instance.isTestnet, coinSymbol: q.fromSymbol)})'
                  : (q.platformFeePct > 0
                      ? '${q.platformFeePct.toStringAsFixed(2)}% (${q.platformFeeAmount.toStringAsFixed(6)} ${q.fromSymbol})'
                      : 'Not available in this quote'),
            ),
            if (dexQ != null || q.platformFeeAmount > 0) ...[
              const SizedBox(height: 8),
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: palette.inputWell,
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: palette.border),
                ),
                child: Column(
                  children: [
                    AtomicFeeSplitBar(
                      palette: palette,
                      lpAmount: lpShareAmt,
                      builderAmount: builderShareAmt,
                      protocolAmount: protocolShareAmt,
                      tokenSymbol: q.fromSymbol,
                      builderHandle: _selectedHookId == '@handle' &&
                              _customHookCtrl.text.trim().isNotEmpty
                          ? _customHookCtrl.text.trim()
                          : '@builder.eqx',
                      feeBps: dexQ?.effectiveFeeBps,
                    ),
                    const SizedBox(height: 10),
                    _quoteRow(
                      'LP Share (50%)',
                      '${lpShareAmt.toStringAsFixed(6)} ${q.fromSymbol}',
                    ),
                    const SizedBox(height: 4),
                    _quoteRow(
                      'App Builder Share (33.33%)',
                      '${builderShareAmt.toStringAsFixed(6)} ${q.fromSymbol}',
                    ),
                    const SizedBox(height: 4),
                    _quoteRow(
                      'Protocol Share (16.67%)',
                      '${protocolShareAmt.toStringAsFixed(6)} ${q.fromSymbol}',
                    ),
                  ],
                ),
              ),
            ],
          ],
          if (dexQ != null) ...[
            const SizedBox(height: 8),
            _quoteRow(
              'Price Impact / Drain',
              '${dexQ.priceImpactPct.toStringAsFixed(2)}% • ${(dexQ.reserveDrainBps / 100).toStringAsFixed(2)}% pool drain',
            ),
            if (dexQ.rebateAtomic > BigInt.zero) ...[
              const SizedBox(height: 8),
              _quoteRow(
                'Protocol Cashback Rebate',
                '+${EquinoxRpcService.formatSmallOrFeeAmount(dexQ.rebateAtomic, isTestnet: dexQ.inputToken == 'tEQX' || NetworkController.instance.isTestnet, coinSymbol: dexQ.inputToken)}',
              ),
            ],
            if (dexQ.emittedEvents.isNotEmpty) ...[
              const SizedBox(height: 8),
              _quoteRow('Hook Events', dexQ.emittedEvents.join(', ')),
            ],
          ] else ...[
            const SizedBox(height: 8),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                const Text(
                  'Price Impact',
                  style: TextStyle(color: Colors.white54, fontSize: 12),
                ),
                Text(
                  '${priceImpactPct.toStringAsFixed(2)}%',
                  style: TextStyle(
                    color: impactColor,
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ),
          ],
          const SizedBox(height: 8),
          _quoteRow(
            'Minimum Received (${_slippagePct.toStringAsFixed(1)}% slip)',
            '${minReceived.toStringAsFixed(6)} ${q.toSymbol}',
          ),
          const SizedBox(height: 8),
          _quoteRow(
            'Pair',
            '${_fromCoin.symbol} / ${_toCoin.symbol}',
          ),
          const SizedBox(height: 8),
          _quoteRow(
            'Route',
            '${fromSpec.chainBadge} → ${toSpec.chainBadge} • ${q.routeDescription}',
          ),
        ],
      ),
    );
  }

  Widget _quoteRow(String label, String value) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        Flexible(
          child: Text(label,
              style: const TextStyle(color: Colors.white54, fontSize: 12)),
        ),
        const SizedBox(width: 8),
        Flexible(
          child: Text(value,
              textAlign: TextAlign.right,
              style: const TextStyle(
                  color: Colors.white,
                  fontSize: 12,
                  fontWeight: FontWeight.w500)),
        ),
      ],
    );
  }

  Widget _buildInfoBox(String title, String msg, Color color) {
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: color.withValues(alpha: 0.5)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(title,
              style: TextStyle(
                  color: color, fontSize: 13, fontWeight: FontWeight.w700)),
          const SizedBox(height: 4),
          Text(msg, style: TextStyle(color: color, fontSize: 11)),
        ],
      ),
    );
  }

  Color _providerColor(SwapProvider p) {
    switch (p) {
      case SwapProvider.lifi:
        return const Color(0xFF38BDF8);
      case SwapProvider.changeNow:
        return const Color(0xFF8B5CF6);
      case SwapProvider.equinoxDex:
        return const Color(0xFF00E5A0);
      case SwapProvider.preview:
        return const Color(0xFFF59E0B);
    }
  }
}

/// Bottom-sheet coin picker
class _CoinPickerSheet extends StatelessWidget {
  final ThemePalette palette;
  final List<SwapCoin> coins;
  final SwapCoin exclude;

  const _CoinPickerSheet({
    required this.palette,
    required this.coins,
    required this.exclude,
  });

  @override
  Widget build(BuildContext context) {
    final filtered =
        coins.where((c) => c.symbol != exclude.symbol).toList();
    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [palette.cardGradientTop, palette.cardGradientBottom],
        ),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
      ),
      padding: const EdgeInsets.fromLTRB(18, 12, 18, 24),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Center(
            child: Container(
              width: 42,
              height: 4,
              decoration: BoxDecoration(
                color: palette.border,
                borderRadius: BorderRadius.circular(10),
              ),
            ),
          ),
          const SizedBox(height: 16),
          Row(
            children: [
              Container(
                width: 32,
                height: 32,
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(
                    color: palette.primary.withValues(alpha: 0.35),
                  ),
                ),
                child: Icon(
                  Icons.toll_rounded,
                  color: palette.primary,
                  size: 17,
                ),
              ),
              const SizedBox(width: 10),
              const Expanded(
                child: Text(
                  'Select Token',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 16.5,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.2,
                  ),
                ),
              ),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                decoration: BoxDecoration(
                  color: palette.inputWell,
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(color: palette.border),
                ),
                child: Text(
                  '${filtered.length} ASSETS',
                  style: const TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.5,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          Flexible(
            child: ListView.separated(
              shrinkWrap: true,
              itemCount: filtered.length,
              separatorBuilder: (_, __) => const SizedBox(height: 8),
              itemBuilder: (ctx, i) {
                final c = filtered[i];
                final spec = CanonicalAssetRegistry.resolve(symbol: c.symbol);
                final color = spec.accentColor;
                return EqxHoverSurface(
                  borderRadius: BorderRadius.circular(14),
                  onTap: () => Navigator.pop(ctx, c),
                  builder: (context, hovered) => Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      color: hovered ? palette.raisedSurface : palette.inputWell,
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(
                        color: hovered
                            ? color.withValues(alpha: 0.45)
                            : palette.border,
                      ),
                    ),
                    child: Row(
                      children: [
                        Container(
                          width: 36,
                          height: 36,
                          decoration: BoxDecoration(
                            color: color.withValues(alpha: 0.14),
                            shape: BoxShape.circle,
                            border: Border.all(
                              color: color.withValues(alpha: 0.42),
                            ),
                          ),
                          child: Center(
                            child: Text(
                              c.symbol.length > 4
                                  ? c.symbol.substring(0, 4)
                                  : c.symbol,
                              style: TextStyle(
                                color: color,
                                fontSize: 10,
                                fontWeight: FontWeight.w800,
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                c.symbol,
                                style: const TextStyle(
                                  color: Colors.white,
                                  fontWeight: FontWeight.w700,
                                  fontSize: 14,
                                ),
                              ),
                              Text(
                                '${spec.titleWithSymbol(c.symbol)} • ${spec.nativeNetwork} • ${spec.defaultPair}',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: ThemePalette.disabledText,
                                  fontSize: 12,
                                ),
                              ),
                            ],
                          ),
                        ),
                        Icon(
                          Icons.chevron_right_rounded,
                          color: hovered ? color : ThemePalette.disabledText,
                          size: 18,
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
    );
  }
}
