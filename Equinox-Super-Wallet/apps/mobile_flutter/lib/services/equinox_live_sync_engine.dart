import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:http/http.dart' as http;

import '../eqx_multichain_vault.dart';
import 'equinox_rpc_service.dart';
import 'equinox_ws_service.dart';
import 'network_controller.dart';

typedef LiveAddressResolver = Future<({String primary, String secondary})?>
    Function(EquinoxNetworkConfig config);

/// Real-time Live Sync Engine combining WebSocket streaming, instant mempool
/// pending UX, lifecycle-aware 3-second fallback polling, and vault-lock cleanup.
class EquinoxLiveSyncEngine extends ChangeNotifier with WidgetsBindingObserver {
  EquinoxLiveSyncEngine({
    EquinoxWsService? wsService,
    http.Client? httpClient,
    NetworkController? networkController,
    this.fallbackPollInterval = const Duration(seconds: 3),
    LiveAddressResolver? addressResolver,
  })  : _wsService = wsService ?? EquinoxWsService(),
        _ownsWsService = wsService == null,
        _httpClient = httpClient,
        _network = networkController ?? NetworkController.instance,
        _addressResolver = addressResolver {
    _wsEventsSub = _wsService.events.listen(_handleWsEvent);
    _wsService.addListener(_onWsStateChanged);
    _network.addListener(_onNetworkChanged);
    EqxMultiChainVault.unlockedNotifier.addListener(_onVaultUnlockedChanged);
    _attachLifecycleObserver();
  }

  final EquinoxWsService _wsService;
  final bool _ownsWsService;
  final http.Client? _httpClient;
  final NetworkController _network;
  final Duration fallbackPollInterval;
  final LiveAddressResolver? _addressResolver;

  final StreamController<String> _receivedToastController =
      StreamController<String>.broadcast();

  StreamSubscription<EquinoxWsEvent>? _wsEventsSub;
  Timer? _fallbackPollTimer;
  bool _lifecycleAttached = false;
  bool _started = false;
  bool _disposed = false;
  bool _isPaused = false;
  bool _isPolling = false;
  int _lastEpoch = -1;

  String? _primaryAddress;
  String? _secondaryAddress;
  BigInt? _confirmedBalanceAtomic;
  String? _confirmedBalanceEqx;
  BigInt _unconfirmedIncomingAtomic = BigInt.zero;
  bool _sawPendingMempool = false;
  bool _pendingFromWsMempool = false;
  String? _lastReceivedToast;

  EquinoxWsService get wsService => _wsService;
  Stream<String> get receivedToasts => _receivedToastController.stream;
  String? get lastReceivedToast => _lastReceivedToast;
  bool get isPolling => _isPolling;
  bool get isPaused => _isPaused;
  bool get isStarted => _started;
  bool get hasFallbackTimer => _fallbackPollTimer?.isActive ?? false;
  String? get confirmedBalanceEqx => _confirmedBalanceEqx;
  BigInt? get confirmedBalanceAtomic => _confirmedBalanceAtomic;
  BigInt get unconfirmedIncomingAtomic => _unconfirmedIncomingAtomic;
  bool get hasPendingIncoming => _unconfirmedIncomingAtomic > BigInt.zero;

  String pendingBadgeText(String symbol) {
    if (_unconfirmedIncomingAtomic <= BigInt.zero) return '';
    return '+${EquinoxRpcService.formatSmallOrFeeAmount(_unconfirmedIncomingAtomic, isTestnet: _network.isTestnet, coinSymbol: symbol)} (Confirming...)';
  }

  void _attachLifecycleObserver() {
    try {
      WidgetsBinding.instance.addObserver(this);
      _lifecycleAttached = true;
    } catch (_) {
      _lifecycleAttached = false;
    }
  }

  /// Starts live WebSocket + fallback sync when vault is unlocked.
  Future<void> start({
    String? primaryAddress,
    String? secondaryAddress,
  }) async {
    if (_disposed) return;
    if (primaryAddress != null && primaryAddress.trim().isNotEmpty) {
      _primaryAddress = primaryAddress.trim();
    }
    if (secondaryAddress != null && secondaryAddress.trim().isNotEmpty) {
      _secondaryAddress = secondaryAddress.trim();
    }
    _lastEpoch = _network.cacheEpoch;

    if (!EqxMultiChainVault.isUnlocked) {
      await stop();
      return;
    }

    _started = true;
    if (!_network.backgroundPollingEnabled) {
      _stopFallbackPolling();
      await _wsService.disconnect();
      return;
    }

    final resolved = await _resolveAddresses(_network.config);
    if (_disposed || !EqxMultiChainVault.isUnlocked || !_started) return;
    if (resolved != null) {
      _primaryAddress = resolved.primary;
      _secondaryAddress = resolved.secondary;
    }

    final addr = _primaryAddress;
    if (addr != null && addr.isNotEmpty) {
      unawaited(
        _wsService.connect(
          rpcUrl: _network.rpcUrl,
          address: addr,
          secondaryAddress: _secondaryAddress,
        ),
      );
    }

    _reconcileFallbackPolling();
  }

  /// Stops WebSocket and cancels all polling timers cleanly (without disposing).
  Future<void> stop() async {
    _started = false;
    _stopFallbackPolling();
    await _wsService.disconnect();
  }

  Future<({String primary, String secondary})?> _resolveAddresses(
    EquinoxNetworkConfig config,
  ) async {
    if (_primaryAddress != null && _primaryAddress!.isNotEmpty) {
      return (
        primary: _primaryAddress!,
        secondary: _secondaryAddress ?? '',
      );
    }
    if (_addressResolver != null) {
      return _addressResolver(config);
    }
    if (!EqxMultiChainVault.isUnlocked) return null;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      return (
        primary: addrs.eqxAddress,
        secondary: addrs.standardEqxAddress,
      );
    } catch (_) {
      return null;
    }
  }

  void _onVaultUnlockedChanged() {
    if (_disposed) return;
    if (!EqxMultiChainVault.isUnlocked) {
      _resetBalanceTracking();
      unawaited(stop());
      notifyListeners();
    } else if (_network.backgroundPollingEnabled) {
      unawaited(start());
    }
  }

  void _onNetworkChanged() {
    if (_disposed) return;
    if (_network.cacheEpoch != _lastEpoch) {
      _lastEpoch = _network.cacheEpoch;
      _primaryAddress = null;
      _secondaryAddress = null;
      _resetBalanceTracking();
      _stopFallbackPolling();
      if (_started &&
          EqxMultiChainVault.isUnlocked &&
          _network.backgroundPollingEnabled) {
        unawaited(start());
      } else {
        unawaited(_wsService.disconnect());
      }
      notifyListeners();
    }
  }

  void _onWsStateChanged() {
    if (_disposed) return;
    _reconcileFallbackPolling();
    notifyListeners();
  }

  void _reconcileFallbackPolling() {
    if (_disposed ||
        !_started ||
        _isPaused ||
        !EqxMultiChainVault.isUnlocked ||
        !_network.backgroundPollingEnabled) {
      _stopFallbackPolling();
      return;
    }
    if (_wsService.isConnected) {
      _stopFallbackPolling();
      return;
    }
    if (_fallbackPollTimer == null || !_fallbackPollTimer!.isActive) {
      _fallbackPollTimer = Timer.periodic(fallbackPollInterval, (_) {
        unawaited(syncNow());
      });
    }
  }

  void _stopFallbackPolling() {
    _fallbackPollTimer?.cancel();
    _fallbackPollTimer = null;
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (_disposed) return;
    if (state == AppLifecycleState.paused) {
      _isPaused = true;
      _stopFallbackPolling();
    } else if (state == AppLifecycleState.resumed) {
      _isPaused = false;
      if (_started &&
          EqxMultiChainVault.isUnlocked &&
          _network.backgroundPollingEnabled) {
        unawaited(syncNow());
        final addr = _primaryAddress;
        if (!_wsService.isConnected && addr != null && addr.isNotEmpty) {
          unawaited(
            _wsService.connect(
              rpcUrl: _network.rpcUrl,
              address: addr,
              secondaryAddress: _secondaryAddress,
            ),
          );
        }
        _reconcileFallbackPolling();
      }
    }
  }

  bool _matchesTrackedAddress(String? eventAddress) {
    if (eventAddress == null || eventAddress.trim().isEmpty) {
      return true;
    }
    final clean = eventAddress.trim();
    if (_primaryAddress != null && _primaryAddress == clean) return true;
    if (_secondaryAddress != null && _secondaryAddress == clean) return true;
    return false;
  }

  void _handleWsEvent(EquinoxWsEvent event) {
    if (_disposed || !EqxMultiChainVault.isUnlocked) return;
    final config = _network.config;
    if (event.chainId != null && event.chainId != config.chainId) {
      return;
    }

    switch (event.type) {
      case EquinoxWsEventType.mempoolTx:
        if (!_matchesTrackedAddress(event.address)) return;
        final pendingDelta =
            event.unconfirmedIncomingAtomic ?? event.amountAtomic ?? BigInt.zero;
        if (pendingDelta > BigInt.zero) {
          _unconfirmedIncomingAtomic = event.unconfirmedIncomingAtomic != null
              ? event.unconfirmedIncomingAtomic!
              : (_unconfirmedIncomingAtomic + pendingDelta);
          _sawPendingMempool = true;
          _pendingFromWsMempool = true;
          notifyListeners();
        } else {
          unawaited(syncNow());
        }
        break;

      case EquinoxWsEventType.balanceUpdated:
        if (!_matchesTrackedAddress(event.address)) return;
        _network.applyLiveNodeUpdate(
          tipHeight: event.tipHeight,
          chainId: event.chainId ?? config.chainId,
          nodeOnline: true,
        );
        BigInt? newAtomic = event.balanceAtomic;
        String? newEqx = event.balanceEqx;
        if (newAtomic == null && newEqx != null) {
          newAtomic = _tryParseEqxToAtomic(newEqx);
        }
        if (newEqx == null && newAtomic != null) {
          newEqx = EquinoxRpcService.formatAtomicToEqx(newAtomic);
        }
        _applySnapshotUpdate(
          balanceAtomic: newAtomic,
          balanceEqx: newEqx,
          unconfirmedIncomingAtomic:
              event.unconfirmedIncomingAtomic ?? BigInt.zero,
          config: config,
          isAuthoritativeWsBalanceEvent: true,
        );
        break;

      case EquinoxWsEventType.newBlock:
        _network.applyLiveNodeUpdate(
          tipHeight: event.tipHeight,
          chainId: event.chainId ?? config.chainId,
          nodeOnline: true,
        );
        unawaited(syncNow());
        break;
    }
  }

  /// Performs a single concurrency-guarded lightweight balance + height sync.
  Future<void> syncNow() async {
    if (_disposed ||
        _isPolling ||
        _isPaused ||
        !EqxMultiChainVault.isUnlocked) {
      return;
    }
    final requestEpoch = _network.cacheEpoch;
    final config = _network.config;
    _isPolling = true;
    try {
      final resolved = await _resolveAddresses(config);
      if (_disposed ||
          !EqxMultiChainVault.isUnlocked ||
          requestEpoch != _network.cacheEpoch) {
        return;
      }
      if (resolved != null) {
        _primaryAddress = resolved.primary;
        _secondaryAddress = resolved.secondary;
      }
      final addr = _primaryAddress;
      if (addr == null || addr.isEmpty) return;

      final rpc = EquinoxRpcService(
        networkConfig: config,
        httpClient: _httpClient,
      );

      EquinoxBalanceSnapshot? snapshot;
      try {
        snapshot = await rpc.getBalanceSnapshot(addr);
      } catch (_) {}

      final stdAddr = _secondaryAddress?.trim() ?? '';
      if ((snapshot == null ||
              (snapshot.balanceAtomic ?? BigInt.zero) == BigInt.zero &&
                  snapshot.unconfirmedIncomingAtomic == BigInt.zero) &&
          stdAddr.isNotEmpty &&
          stdAddr != addr) {
        try {
          final stdSnap = await rpc.getBalanceSnapshot(stdAddr);
          if (snapshot == null ||
              (stdSnap.balanceAtomic ?? BigInt.zero) > BigInt.zero ||
              stdSnap.unconfirmedIncomingAtomic > BigInt.zero) {
            snapshot = stdSnap;
          }
        } catch (_) {}
      }

      if (_disposed ||
          !EqxMultiChainVault.isUnlocked ||
          requestEpoch != _network.cacheEpoch) {
        return;
      }

      if (snapshot != null) {
        _network.applyLiveNodeUpdate(
          tipHeight: snapshot.blockHeight,
          chainId: config.chainId,
          nodeOnline: true,
        );
        _applySnapshotUpdate(
          balanceAtomic: snapshot.balanceAtomic,
          balanceEqx: snapshot.balanceEqx,
          unconfirmedIncomingAtomic: snapshot.unconfirmedIncomingAtomic,
          config: config,
        );
        if (snapshot.blockHeight == null) {
          unawaited(_syncTipHeightFallback(rpc, config, requestEpoch));
        }
      }
    } finally {
      _isPolling = false;
    }
  }

  Future<void> _syncTipHeightFallback(
    EquinoxRpcService rpc,
    EquinoxNetworkConfig config,
    int requestEpoch,
  ) async {
    try {
      final status = await rpc.getNodeStatus();
      if (_disposed || requestEpoch != _network.cacheEpoch) return;
      final rawH = status['tip_height'] ?? status['best_height'];
      final height = rawH is int
          ? rawH
          : (rawH is num ? rawH.toInt() : int.tryParse('$rawH'));
      final rawCid = status['chain_id'];
      final cid = rawCid is int
          ? rawCid
          : (rawCid is num ? rawCid.toInt() : int.tryParse('$rawCid'));
      _network.applyLiveNodeUpdate(
        tipHeight: height,
        chainId: cid ?? config.chainId,
        nodeOnline: true,
      );
    } catch (_) {}
  }

  void _applySnapshotUpdate({
    required BigInt? balanceAtomic,
    required String? balanceEqx,
    required BigInt unconfirmedIncomingAtomic,
    required EquinoxNetworkConfig config,
    bool isAuthoritativeWsBalanceEvent = false,
  }) {
    var changed = false;
    var confirmedIncrease = false;

    if (balanceAtomic != null) {
      final prev = _confirmedBalanceAtomic;
      if (prev != null && balanceAtomic > prev) {
        final delta = balanceAtomic - prev;
        _emitReceivedToast(delta, config.symbol);
        _sawPendingMempool = false;
        _pendingFromWsMempool = false;
        confirmedIncrease = true;
      } else if (prev == null &&
          _sawPendingMempool &&
          balanceAtomic > BigInt.zero) {
        _emitReceivedToast(balanceAtomic, config.symbol);
        _sawPendingMempool = false;
        _pendingFromWsMempool = false;
        confirmedIncrease = true;
      }
      if (prev != balanceAtomic) {
        _confirmedBalanceAtomic = balanceAtomic;
        _confirmedBalanceEqx =
            balanceEqx ?? EquinoxRpcService.formatAtomicToEqx(balanceAtomic);
        changed = true;
      }
    } else if (balanceEqx != null && balanceEqx != _confirmedBalanceEqx) {
      _confirmedBalanceEqx = balanceEqx;
      changed = true;
    }

    if (isAuthoritativeWsBalanceEvent) {
      _pendingFromWsMempool = false;
    }

    final canClearWsMempoolPending = isAuthoritativeWsBalanceEvent ||
        !_pendingFromWsMempool ||
        confirmedIncrease;

    if (unconfirmedIncomingAtomic > BigInt.zero) {
      if (unconfirmedIncomingAtomic != _unconfirmedIncomingAtomic) {
        _unconfirmedIncomingAtomic = unconfirmedIncomingAtomic;
        changed = true;
      }
      _sawPendingMempool = true;
    } else if (canClearWsMempoolPending &&
        _unconfirmedIncomingAtomic != BigInt.zero) {
      _unconfirmedIncomingAtomic = BigInt.zero;
      _sawPendingMempool = false;
      changed = true;
    }

    if (changed) {
      notifyListeners();
    }
  }

  void _emitReceivedToast(BigInt deltaAtomic, String symbol) {
    if (deltaAtomic <= BigInt.zero) return;
    final msg =
        'Received +${EquinoxRpcService.formatAtomicToEqx(deltaAtomic)} $symbol';
    _lastReceivedToast = msg;
    if (!_receivedToastController.isClosed) {
      _receivedToastController.add(msg);
    }
  }

  void seedBaselineIfEmpty(String balanceEqx) {
    if (_disposed || _confirmedBalanceAtomic != null) return;
    final parsed = _tryParseEqxToAtomic(balanceEqx);
    if (parsed == null) return;
    _confirmedBalanceAtomic = parsed;
    _confirmedBalanceEqx = EquinoxRpcService.formatAtomicToEqx(parsed);
  }

  /// Syncs the confirmed balance baseline after an explicit external RPC refresh
  /// (e.g. faucet claim or send) without emitting a duplicate Received toast.
  void syncExternalConfirmedBalance(String balanceEqx) {
    if (_disposed) return;
    final parsed = _tryParseEqxToAtomic(balanceEqx);
    if (parsed == null) return;
    _confirmedBalanceAtomic = parsed;
    _confirmedBalanceEqx = EquinoxRpcService.formatAtomicToEqx(parsed);
  }

  void _resetBalanceTracking() {
    _confirmedBalanceAtomic = null;
    _confirmedBalanceEqx = null;
    _unconfirmedIncomingAtomic = BigInt.zero;
    _sawPendingMempool = false;
    _pendingFromWsMempool = false;
    _lastReceivedToast = null;
  }

  static BigInt? _tryParseEqxToAtomic(String eqx) {
    final trimmed = eqx.trim();
    if (trimmed == '0' || trimmed == '0.0' || trimmed == '0.00000000') {
      return BigInt.zero;
    }
    try {
      return EquinoxRpcService.parseDecimalEqxToAtomic(trimmed);
    } catch (_) {
      return null;
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _started = false;
    _stopFallbackPolling();
    if (_lifecycleAttached) {
      try {
        WidgetsBinding.instance.removeObserver(this);
      } catch (_) {}
      _lifecycleAttached = false;
    }
    _network.removeListener(_onNetworkChanged);
    EqxMultiChainVault.unlockedNotifier.removeListener(_onVaultUnlockedChanged);
    _wsService.removeListener(_onWsStateChanged);
    unawaited(_wsEventsSub?.cancel());
    _wsEventsSub = null;
    if (_ownsWsService) {
      _wsService.dispose();
    } else {
      unawaited(_wsService.disconnect());
    }
    unawaited(_receivedToastController.close());
    super.dispose();
  }
}
