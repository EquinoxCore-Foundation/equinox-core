import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';

import 'equinox_rpc_service.dart';
import 'equinox_ws_transport.dart';
import 'equinox_ws_transport_stub.dart'
    if (dart.library.io) 'equinox_ws_transport_io.dart'
    if (dart.library.js_interop) 'equinox_ws_transport_web.dart';

enum EquinoxWsConnectionState {
  disconnected,
  connecting,
  connected,
}

enum EquinoxWsEventType {
  mempoolTx,
  balanceUpdated,
  newBlock,
}

class EquinoxWsEvent {
  const EquinoxWsEvent({
    required this.type,
    this.address,
    this.balanceAtomic,
    this.balanceEqx,
    this.unconfirmedIncomingAtomic,
    this.unconfirmedIncomingEqx,
    this.amountAtomic,
    this.amountEqx,
    this.tipHeight,
    this.chainId,
    this.txid,
    this.raw = const <String, dynamic>{},
  });

  final EquinoxWsEventType type;
  final String? address;
  final BigInt? balanceAtomic;
  final String? balanceEqx;
  final BigInt? unconfirmedIncomingAtomic;
  final String? unconfirmedIncomingEqx;
  final BigInt? amountAtomic;
  final String? amountEqx;
  final int? tipHeight;
  final int? chainId;
  final String? txid;
  final Map<String, dynamic> raw;

  static EquinoxWsEvent? tryParse(String rawMessage) {
    final trimmed = rawMessage.trim();
    if (trimmed.isEmpty) return null;
    dynamic decoded;
    try {
      decoded = jsonDecode(trimmed);
    } catch (_) {
      return null;
    }
    if (decoded is! Map) return null;
    final map = Map<String, dynamic>.from(decoded);

    // Support both flat WS events and JSON-RPC / SubscriptionEvent envelopes.
    final payloadMap = map['payload'] is Map
        ? Map<String, dynamic>.from(map['payload'] as Map)
        : (map['params'] is Map
            ? Map<String, dynamic>.from(map['params'] as Map)
            : (map['data'] is Map
                ? Map<String, dynamic>.from(map['data'] as Map)
                : map));

    final rawKind = (map['event'] ??
            map['type'] ??
            map['method'] ??
            map['topic'] ??
            payloadMap['event'] ??
            payloadMap['type'] ??
            '')
        .toString()
        .trim()
        .toLowerCase();

    EquinoxWsEventType? eventType;
    if (rawKind == 'mempool_tx' ||
        rawKind == 'pending_tx' ||
        rawKind == 'pendingtransactions') {
      eventType = EquinoxWsEventType.mempoolTx;
    } else if (rawKind == 'balance_updated' ||
        rawKind == 'address_activity' ||
        rawKind == 'addressactivity') {
      eventType = EquinoxWsEventType.balanceUpdated;
    } else if (rawKind == 'new_block' ||
        rawKind == 'new_head' ||
        rawKind == 'newheads' ||
        rawKind == 'block_sealed') {
      eventType = EquinoxWsEventType.newBlock;
    } else if (map['topic'] is Map) {
      final topicMap = Map<String, dynamic>.from(map['topic'] as Map);
      if (topicMap.containsKey('AddressActivity')) {
        eventType = EquinoxWsEventType.balanceUpdated;
      } else if (topicMap.containsKey('PendingTransactions')) {
        eventType = EquinoxWsEventType.mempoolTx;
      } else if (topicMap.containsKey('NewHeads')) {
        eventType = EquinoxWsEventType.newBlock;
      }
    }

    if (eventType == null) return null;

    final addr = (payloadMap['address'] ??
            payloadMap['recipient'] ??
            payloadMap['to'] ??
            map['address'])
        ?.toString()
        .trim();

    final balanceEqx = EquinoxRpcService.parseBalanceEqx(payloadMap);
    final balanceAtomic = _tryBigInt(
      payloadMap['spendable_atomic'] ??
          payloadMap['balance_atomic'] ??
          payloadMap['total_atomic'],
    );
    final unconfirmedAtomic = _tryBigInt(
      payloadMap['unconfirmed_incoming'] ??
          payloadMap['pending_incoming_atomic'],
    );
    final amountAtomic = _tryBigInt(
      payloadMap['amount_atomic'] ??
          payloadMap['value_atomic'] ??
          unconfirmedAtomic,
    );

    final unconfirmedEqx = payloadMap['unconfirmed_incoming_eqx']?.toString() ??
        (unconfirmedAtomic != null
            ? EquinoxRpcService.formatAtomicToEqx(unconfirmedAtomic)
            : null);
    final amountEqx = payloadMap['amount_eqx']?.toString() ??
        (amountAtomic != null
            ? EquinoxRpcService.formatAtomicToEqx(amountAtomic)
            : null);

    final tipHeight = _tryInt(
      payloadMap['tip_height'] ??
          payloadMap['best_height'] ??
          payloadMap['block_height'] ??
          payloadMap['height'] ??
          map['tip_height'],
    );
    final chainId = _tryInt(payloadMap['chain_id'] ?? map['chain_id']);
    final txid = (payloadMap['txid'] ?? payloadMap['tx_hash'])?.toString();

    return EquinoxWsEvent(
      type: eventType,
      address: (addr != null && addr.isNotEmpty) ? addr : null,
      balanceAtomic: balanceAtomic,
      balanceEqx: balanceEqx,
      unconfirmedIncomingAtomic: unconfirmedAtomic,
      unconfirmedIncomingEqx: unconfirmedEqx,
      amountAtomic: amountAtomic,
      amountEqx: amountEqx,
      tipHeight: tipHeight,
      chainId: chainId,
      txid: txid,
      raw: payloadMap,
    );
  }

  static BigInt? _tryBigInt(dynamic raw) {
    if (raw == null) return null;
    if (raw is int) return raw >= 0 ? BigInt.from(raw) : null;
    if (raw is num && raw.isFinite && raw >= 0) {
      return BigInt.from(raw.truncate());
    }
    if (raw is String) {
      final parsed = BigInt.tryParse(raw.trim());
      if (parsed != null && parsed >= BigInt.zero) return parsed;
    }
    return null;
  }

  static int? _tryInt(dynamic raw) {
    if (raw is int) return raw;
    if (raw is num && raw.isFinite) return raw.toInt();
    if (raw is String) return int.tryParse(raw.trim());
    return null;
  }
}

/// Cross-platform WebSocket client for real-time Equinox L1 address & block streaming.
class EquinoxWsService extends ChangeNotifier {
  EquinoxWsService({
    EquinoxWsConnector? connector,
    this.connectTimeout = const Duration(seconds: 6),
    List<Duration>? backoffSchedule,
  })  : _connector = connector,
        _backoffSchedule = backoffSchedule ?? defaultBackoffSchedule;

  static const List<Duration> defaultBackoffSchedule = <Duration>[
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 5),
    Duration(seconds: 10),
  ];

  final EquinoxWsConnector? _connector;
  final Duration connectTimeout;
  final List<Duration> _backoffSchedule;

  final StreamController<EquinoxWsEvent> _eventsController =
      StreamController<EquinoxWsEvent>.broadcast();

  EquinoxWsConnectionState _state = EquinoxWsConnectionState.disconnected;
  EquinoxWsTransport? _transport;
  StreamSubscription<String>? _messageSub;
  Timer? _reconnectTimer;
  EquinoxWsCancelToken? _activeConnectCancelToken;

  String? _activeRpcUrl;
  String? _activeAddress;
  String? _secondaryAddress;
  int _generation = 0;
  int _reconnectAttempt = 0;
  bool _shouldStayConnected = false;
  bool _disposed = false;
  String? _lastError;

  Stream<EquinoxWsEvent> get events => _eventsController.stream;
  EquinoxWsConnectionState get state => _state;
  bool get isConnected => _state == EquinoxWsConnectionState.connected;
  bool get isConnecting => _state == EquinoxWsConnectionState.connecting;
  bool get hasReconnectTimer => _reconnectTimer?.isActive ?? false;
  int get reconnectAttempt => _reconnectAttempt;
  String? get lastError => _lastError;
  Uri? get activeWsUri =>
      _activeRpcUrl == null ? null : buildWebSocketUri(_activeRpcUrl!);

  /// Derives a `ws://` or `wss://.../ws` endpoint from any HTTP/HTTPS RPC URL.
  static Uri? buildWebSocketUri(String rpcUrl) {
    final trimmed = rpcUrl.trim();
    if (trimmed.isEmpty || trimmed.contains(' ') || trimmed.contains('@')) {
      return null;
    }
    final parsed = Uri.tryParse(trimmed);
    if (parsed == null || parsed.host.isEmpty) return null;

    final String wsScheme;
    switch (parsed.scheme.toLowerCase()) {
      case 'https':
        wsScheme = 'wss';
        break;
      case 'http':
        wsScheme = 'ws';
        break;
      case 'wss':
      case 'ws':
        wsScheme = parsed.scheme.toLowerCase();
        break;
      default:
        return null;
    }

    var path = parsed.path;
    if (path.isEmpty || path == '/') {
      path = '/ws';
    } else if (!path.endsWith('/ws')) {
      path = path.endsWith('/') ? '${path}ws' : '$path/ws';
    }

    return parsed.replace(
      scheme: wsScheme,
      path: path,
      query: null,
      fragment: null,
    );
  }

  /// Connects (or re-subscribes) to the active RPC's WebSocket stream for [address].
  Future<void> connect({
    required String rpcUrl,
    required String address,
    String? secondaryAddress,
  }) async {
    if (_disposed) return;
    final cleanAddr = address.trim();
    if (cleanAddr.isEmpty) return;

    final cleanSecondary = secondaryAddress?.trim();
    final wsUri = buildWebSocketUri(rpcUrl);
    if (wsUri == null) {
      _lastError = 'Invalid RPC URL for WebSocket: $rpcUrl';
      return;
    }

    final sameTarget = _shouldStayConnected &&
        _activeRpcUrl == rpcUrl &&
        _activeAddress == cleanAddr &&
        _secondaryAddress == cleanSecondary &&
        (_state == EquinoxWsConnectionState.connected ||
            _state == EquinoxWsConnectionState.connecting);
    if (sameTarget) {
      return;
    }

    final targetGen = _generation + 1;
    await _teardownTransport(resetReconnect: true);
    if (_disposed || _generation != targetGen) return;

    _shouldStayConnected = true;
    _activeRpcUrl = rpcUrl;
    _activeAddress = cleanAddr;
    _secondaryAddress =
        (cleanSecondary != null && cleanSecondary.isNotEmpty)
            ? cleanSecondary
            : null;
    _reconnectAttempt = 0;

    await _openSocket(targetGen);
  }

  Future<EquinoxWsTransport> _invokeConnector(
    Uri wsUri, {
    required EquinoxWsCancelToken cancelToken,
  }) {
    final connector = _connector;
    if (connector == null) {
      return connectPlatformWebSocket(
        wsUri,
        connectTimeout: connectTimeout,
        cancelToken: cancelToken,
      );
    }
    if (connector is EquinoxWsCancellableConnector) {
      return connector(
        wsUri,
        connectTimeout: connectTimeout,
        cancelToken: cancelToken,
      );
    }

    final cancelCompleter = Completer<EquinoxWsTransport>();
    void onCancel() {
      if (!cancelCompleter.isCompleted) {
        cancelCompleter.completeError(
          StateError('WebSocket connection cancelled for $wsUri'),
        );
      }
    }

    cancelToken.addListener(onCancel);
    connector(wsUri, connectTimeout: connectTimeout).then(
      (EquinoxWsTransport transport) {
        cancelToken.removeListener(onCancel);
        if (cancelToken.isCancelled || _disposed) {
          unawaited(transport.close());
          return;
        }
        if (!cancelCompleter.isCompleted) {
          cancelCompleter.complete(transport);
        }
      },
      onError: (Object error, StackTrace stackTrace) {
        cancelToken.removeListener(onCancel);
        if (!cancelCompleter.isCompleted) {
          cancelCompleter.completeError(error, stackTrace);
        }
      },
    );
    return cancelCompleter.future;
  }

  Future<void> _openSocket(int gen) async {
    if (_disposed || !_shouldStayConnected || gen != _generation) return;
    final rpcUrl = _activeRpcUrl;
    final address = _activeAddress;
    if (rpcUrl == null || address == null) return;
    final wsUri = buildWebSocketUri(rpcUrl);
    if (wsUri == null) return;

    _setState(EquinoxWsConnectionState.connecting);
    _activeConnectCancelToken?.cancel();
    final cancelToken = EquinoxWsCancelToken();
    _activeConnectCancelToken = cancelToken;
    try {
      final transport = await _invokeConnector(
        wsUri,
        cancelToken: cancelToken,
      );
      if (identical(_activeConnectCancelToken, cancelToken)) {
        _activeConnectCancelToken = null;
      }
      if (_disposed || !_shouldStayConnected || gen != _generation) {
        cancelToken.cancel();
        await transport.close();
        return;
      }

      _transport = transport;
      _reconnectAttempt = 0;
      _lastError = null;
      _setState(EquinoxWsConnectionState.connected);

      _sendSubscriptions(transport, address, _secondaryAddress);

      _messageSub = transport.messages.listen(
        (raw) {
          if (_disposed || gen != _generation) return;
          final ev = EquinoxWsEvent.tryParse(raw);
          if (ev != null && !_eventsController.isClosed) {
            _eventsController.add(ev);
          }
        },
        onError: (Object err) {
          _lastError = err.toString();
        },
      );

      unawaited(
        transport.done.then(
          (_) => _handleTransportDropped(gen),
          onError: (Object err) {
            _lastError = err.toString();
            _handleTransportDropped(gen);
          },
        ),
      );
    } on Object catch (e) {
      if (identical(_activeConnectCancelToken, cancelToken)) {
        _activeConnectCancelToken = null;
      }
      if (_disposed || !_shouldStayConnected || gen != _generation) return;
      _lastError = e.toString();
      _setState(EquinoxWsConnectionState.disconnected);
      if (_connector == null && e is WebSocketUnsupportedInTestException) {
        return;
      }
      _scheduleReconnect(gen);
    }
  }

  void _sendSubscriptions(
    EquinoxWsTransport transport,
    String primaryAddress,
    String? secondaryAddress,
  ) {
    try {
      transport.sendText(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': 1,
          'method': 'subscribe_address',
          'params': <String, dynamic>{'address': primaryAddress},
        }),
      );
      if (secondaryAddress != null &&
          secondaryAddress.isNotEmpty &&
          secondaryAddress != primaryAddress) {
        transport.sendText(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': 2,
            'method': 'subscribe_address',
            'params': <String, dynamic>{'address': secondaryAddress},
          }),
        );
      }
      transport.sendText(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': 3,
          'method': 'subscribe_blocks',
          'params': const <String, dynamic>{},
        }),
      );
    } catch (e) {
      _lastError = e.toString();
    }
  }

  void _handleTransportDropped(int gen) {
    if (_disposed || gen != _generation) return;
    final sub = _messageSub;
    _messageSub = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
    _transport = null;
    _setState(EquinoxWsConnectionState.disconnected);
    if (_shouldStayConnected) {
      _scheduleReconnect(gen);
    }
  }

  void _scheduleReconnect(int gen) {
    if (_disposed || !_shouldStayConnected || gen != _generation) return;
    _reconnectTimer?.cancel();
    final idx = _reconnectAttempt < _backoffSchedule.length
        ? _reconnectAttempt
        : _backoffSchedule.length - 1;
    final delay = _backoffSchedule[idx];
    _reconnectAttempt += 1;
    _reconnectTimer = Timer(delay, () {
      if (_disposed || !_shouldStayConnected || gen != _generation) return;
      unawaited(_openSocket(gen));
    });
  }

  Future<void> _teardownTransport({required bool resetReconnect}) async {
    _generation += 1;
    _activeConnectCancelToken?.cancel();
    _activeConnectCancelToken = null;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    if (resetReconnect) {
      _reconnectAttempt = 0;
    }
    final sub = _messageSub;
    _messageSub = null;
    if (sub != null) {
      await sub.cancel();
    }
    final existing = _transport;
    _transport = null;
    if (existing != null) {
      await existing.close();
    }
  }

  /// Immediately disconnects and cancels all reconnect timers (e.g., on vault lock).
  Future<void> disconnect() async {
    _shouldStayConnected = false;
    _activeAddress = null;
    _secondaryAddress = null;
    _activeRpcUrl = null;
    await _teardownTransport(resetReconnect: true);
    _setState(EquinoxWsConnectionState.disconnected);
  }

  void _setState(EquinoxWsConnectionState next) {
    if (_state == next || _disposed) return;
    _state = next;
    notifyListeners();
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _shouldStayConnected = false;
    _generation += 1;
    _activeConnectCancelToken?.cancel();
    _activeConnectCancelToken = null;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    final sub = _messageSub;
    _messageSub = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
    final existing = _transport;
    _transport = null;
    if (existing != null) {
      unawaited(existing.close());
    }
    unawaited(_eventsController.close());
    super.dispose();
  }
}
