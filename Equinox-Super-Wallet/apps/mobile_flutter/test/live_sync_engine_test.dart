import 'dart:async';
import 'dart:convert';

import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/services/equinox_live_sync_engine.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/equinox_ws_service.dart';
import 'package:equinox_super_wallet/services/equinox_ws_transport.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

class _FakeWsTransport implements EquinoxWsTransport {
  final StreamController<String> _messages = StreamController<String>.broadcast();
  final Completer<void> _done = Completer<void>();
  final List<String> sentPayloads = <String>[];
  bool _closed = false;

  @override
  Stream<String> get messages => _messages.stream;

  @override
  Future<void> get done => _done.future;

  @override
  bool get isClosed => _closed;

  @override
  void sendText(String payload) {
    if (!_closed) {
      sentPayloads.add(payload);
    }
  }

  void emitJson(Map<String, dynamic> map) {
    if (!_closed && !_messages.isClosed) {
      _messages.add(jsonEncode(map));
    }
  }

  void simulateServerDrop() {
    if (!_closed) {
      _closed = true;
      if (!_done.isCompleted) {
        _done.complete();
      }
      if (!_messages.isClosed) {
        unawaited(_messages.close());
      }
    }
  }

  @override
  Future<void> close() async {
    simulateServerDrop();
  }
}

MockClient _buildBalanceMockClient({
  String balanceAtomic = '500000000',
  String unconfirmedIncoming = '0',
  int tipHeight = 42,
  void Function(int callCount)? onGetBalance,
}) {
  var balCalls = 0;
  return MockClient((req) async {
    final decoded = jsonDecode(req.body) as Map<String, dynamic>;
    final method = decoded['method'] as String;
    if (method == 'eqx_getBalance') {
      balCalls += 1;
      onGetBalance?.call(balCalls);
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {
            'balance_atomic': balanceAtomic,
            'spendable_atomic': balanceAtomic,
            'unconfirmed_incoming': unconfirmedIncoming,
            'unconfirmed_outgoing': '0',
            'block_height': tipHeight,
          },
        }),
        200,
      );
    }
    if (method == 'eqx_getMetrics' || method == 'eqx_getChainInfo') {
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {
            'chain_id': 9333,
            'tip_height': tipHeight,
            'best_height': tipHeight,
          },
        }),
        200,
      );
    }
    return http.Response(
      jsonEncode({'jsonrpc': '2.0', 'id': decoded['id'], 'result': {}}),
      200,
    );
  });
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  setUp(() {
    EqxMultiChainVault.lockVault();
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  tearDown(() {
    EqxMultiChainVault.lockVault();
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  test('buildWebSocketUri converts http/https RPC URLs and blocks @ bypass', () {
    expect(
      EquinoxWsService.buildWebSocketUri('https://equinox-core.onrender.com')
          .toString(),
      'wss://equinox-core.onrender.com/ws',
    );
    expect(
      EquinoxWsService.buildWebSocketUri('http://127.0.0.1:9333').toString(),
      'ws://127.0.0.1:9333/ws',
    );
    expect(
      EquinoxWsService.buildWebSocketUri('https://node.example:8443/rpc/ws')
          .toString(),
      'wss://node.example:8443/rpc/ws',
    );
    expect(
      EquinoxWsService.buildWebSocketUri('http://127.0.0.1:@evil.com'),
      isNull,
    );
  });

  test(
      'EquinoxRpcService sends Connection: close and retries transient ClientException up to 2 times',
      () async {
    var attempts = 0;
    String? seenConnectionHeader;
    final mockClient = MockClient((req) async {
      attempts += 1;
      seenConnectionHeader = req.headers['Connection'] ?? req.headers['connection'];
      if (attempts < 3) {
        throw http.ClientException('Render stale socket closed');
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': 1,
          'result': {
            'spendable_atomic': '250000000',
            'unconfirmed_incoming': '0',
            'block_height': 99,
          },
        }),
        200,
      );
    });

    final rpc = EquinoxRpcService(
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: mockClient,
    );
    final snap = await rpc.getBalanceSnapshot('teqx1test');
    expect(attempts, 3);
    expect(seenConnectionHeader, 'close');
    expect(snap.balanceEqx, '2.50000000');
    expect(snap.blockHeight, 99);
  });

  test(
      'EquinoxWsService subscribes on connect and reconnects with exponential backoff (1s -> 2s -> 5s -> 10s)',
      () async {
    var connectCalls = 0;
    late _FakeWsTransport activeTransport;
    final ws = EquinoxWsService(
      backoffSchedule: const [
        Duration(milliseconds: 20),
        Duration(milliseconds: 40),
        Duration(milliseconds: 80),
        Duration(milliseconds: 160),
      ],
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async {
        connectCalls += 1;
        if (connectCalls <= 2) {
          throw StateError('Transient WS failure #$connectCalls');
        }
        activeTransport = _FakeWsTransport();
        return activeTransport;
      },
    );
    addTearDown(ws.dispose);

    expect(
      EquinoxWsService.defaultBackoffSchedule,
      const [
        Duration(seconds: 1),
        Duration(seconds: 2),
        Duration(seconds: 5),
        Duration(seconds: 10),
      ],
    );

    await ws.connect(
      rpcUrl: 'https://equinox-core.onrender.com',
      address: 'teqx1primary',
      secondaryAddress: 'E1secondary',
    );
    expect(ws.isConnected, isFalse);
    expect(ws.reconnectAttempt, 1);

    await Future<void>.delayed(const Duration(milliseconds: 95));
    expect(ws.isConnected, isTrue);
    expect(connectCalls, 3);

    final methods = activeTransport.sentPayloads
        .map((raw) => (jsonDecode(raw) as Map<String, dynamic>)['method'])
        .toList();
    expect(
      methods,
      ['subscribe_address', 'subscribe_address', 'subscribe_blocks'],
    );
  });

  testWidgets(
      '(a) WS balance_updated updates dashboard balance and block height without manual refresh or network switch',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 960));

    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    final fakeTransport = _FakeWsTransport();
    final ws = EquinoxWsService(
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async =>
          fakeTransport,
    );
    final mockClient = _buildBalanceMockClient(
      balanceAtomic: '500000000', // 5.00000000 tEQX
      tipHeight: 42,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxCleanWalletTab(
            eqxHttpClient: mockClient,
            wsService: ws,
            initialUsdPrices: const {'BTC': 97000.0},
          ),
        ),
      ),
    );
    await tester.pump();
    for (var i = 0; i < 40; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pump();
      if (ws.isConnected &&
          find.textContaining('5.00000000').evaluate().isNotEmpty &&
          find.textContaining('#42').evaluate().isNotEmpty) {
        break;
      }
    }

    expect(find.textContaining('5.00000000'), findsWidgets);
    expect(find.textContaining('#42'), findsOneWidget);
    expect(ws.isConnected, isTrue);

    // Push WS balance_updated event -> immediate dashboard balance & block height update
    fakeTransport.emitJson({
      'event': 'balance_updated',
      'chain_id': 9333,
      'spendable_atomic': '1750000000', // 17.50000000 tEQX
      'unconfirmed_incoming': '0',
      'tip_height': 43,
    });
    for (var i = 0; i < 20; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 25)),
      );
      await tester.pump();
      if (find.textContaining('17.50000000').evaluate().isNotEmpty &&
          find.textContaining('#43').evaluate().isNotEmpty) {
        break;
      }
    }

    expect(find.textContaining('17.50000000'), findsWidgets);
    expect(find.textContaining('#43'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      '(b) WS mempool_tx displays Confirming pending badge and confirmation triggers Received green toast',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 960));

    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    final fakeTransport = _FakeWsTransport();
    final ws = EquinoxWsService(
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async =>
          fakeTransport,
    );
    final mockClient = _buildBalanceMockClient(
      balanceAtomic: '500000000', // 5.00000000 tEQX
      tipHeight: 100,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxCleanWalletTab(
            eqxHttpClient: mockClient,
            wsService: ws,
            initialUsdPrices: const {'BTC': 97000.0},
          ),
        ),
      ),
    );
    await tester.pump();
    for (var i = 0; i < 40; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pump();
      if (ws.isConnected &&
          find.textContaining('5.00000000').evaluate().isNotEmpty) {
        break;
      }
    }

    // 1. Incoming mempool_tx event -> subtle Confirming badge appears before block confirmation
    fakeTransport.emitJson({
      'event': 'mempool_tx',
      'chain_id': 9333,
      'amount_atomic': '250000000', // +2.50000000 tEQX
      'txid': 'aa' * 32,
    });
    for (var i = 0; i < 20; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 25)),
      );
      await tester.pump();
      if (find
          .byKey(const ValueKey('dashboard-pending-badge'))
          .evaluate()
          .isNotEmpty) {
        break;
      }
    }

    expect(find.byKey(const ValueKey('dashboard-pending-badge')), findsOneWidget);
    expect(find.text('+2.50000000 tEQX (Confirming...)'), findsOneWidget);

    // 2. Block confirms -> balance_updated clears pending badge and triggers Received toast
    fakeTransport.emitJson({
      'event': 'balance_updated',
      'chain_id': 9333,
      'spendable_atomic': '750000000', // 7.50000000 tEQX
      'unconfirmed_incoming': '0',
      'tip_height': 101,
    });
    for (var i = 0; i < 20; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 25)),
      );
      await tester.pump();
      if (find.textContaining('7.50000000').evaluate().isNotEmpty &&
          find
              .byKey(const ValueKey('dashboard-received-toast'))
              .evaluate()
              .isNotEmpty) {
        break;
      }
    }

    expect(find.byKey(const ValueKey('dashboard-pending-badge')), findsNothing);
    expect(find.textContaining('7.50000000'), findsWidgets);
    expect(find.byKey(const ValueKey('dashboard-received-toast')), findsOneWidget);
    expect(find.text('Received +2.50000000 tEQX'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  test(
      '(c) Fallback polling activates automatically when WS is unavailable and respects lifecycle pause/resume',
      () async {
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    var pollCount = 0;
    final mockClient = _buildBalanceMockClient(
      balanceAtomic: '1000000000',
      unconfirmedIncoming: '300000000',
      tipHeight: 55,
      onGetBalance: (count) => pollCount = count,
    );
    final ws = EquinoxWsService(
      backoffSchedule: const [Duration(seconds: 30)],
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async {
        throw StateError('HTTP-only Render node without WS');
      },
    );
    final engine = EquinoxLiveSyncEngine(
      wsService: ws,
      httpClient: mockClient,
      fallbackPollInterval: const Duration(milliseconds: 40),
      addressResolver: (_) async => (primary: 'teqx1demo', secondary: ''),
    );
    addTearDown(engine.dispose);

    await engine.start();
    expect(ws.isConnected, isFalse);
    expect(engine.hasFallbackTimer, isTrue);

    await Future<void>.delayed(const Duration(milliseconds: 110));
    expect(pollCount, greaterThanOrEqualTo(1));
    expect(engine.confirmedBalanceEqx, '10.00000000');
    expect(engine.pendingBadgeText('tEQX'), '+3.00000000 tEQX (Confirming...)');
    expect(NetworkController.instance.liveTipHeight, 55);

    // Pausing app lifecycle stops fallback polling
    engine.didChangeAppLifecycleState(AppLifecycleState.paused);
    expect(engine.hasFallbackTimer, isFalse);
    final countWhenPaused = pollCount;
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(pollCount, countWhenPaused);

    // Resuming app lifecycle triggers immediate sync and restarts fallback polling
    engine.didChangeAppLifecycleState(AppLifecycleState.resumed);
    await Future<void>.delayed(const Duration(milliseconds: 25));
    expect(pollCount, greaterThan(countWhenPaused));
    expect(engine.hasFallbackTimer, isTrue);
  });

  test('(d) Locking vault and disposing engine close all sockets and cancel all timers',
      () async {
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    final fakeTransport = _FakeWsTransport();
    final ws = EquinoxWsService(
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async =>
          fakeTransport,
    );
    final engine = EquinoxLiveSyncEngine(
      wsService: ws,
      httpClient: _buildBalanceMockClient(),
      fallbackPollInterval: const Duration(milliseconds: 50),
      addressResolver: (_) async => (primary: 'teqx1locktest', secondary: ''),
    );

    await engine.start();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(ws.isConnected, isTrue);
    expect(fakeTransport.isClosed, isFalse);
    expect(engine.hasFallbackTimer, isFalse); // WS active -> polling suppressed

    // Simulate WS drop -> fallback timer & reconnect timer both arm
    fakeTransport.simulateServerDrop();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(ws.hasReconnectTimer, isTrue);
    expect(engine.hasFallbackTimer, isTrue);

    // Locking the vault must immediately cancel every timer and close sockets
    EqxMultiChainVault.lockVault();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(ws.isConnected, isFalse);
    expect(ws.hasReconnectTimer, isFalse);
    expect(engine.hasFallbackTimer, isFalse);
    expect(fakeTransport.isClosed, isTrue);

    // Re-unlock with connected transport, then test dispose() cleanup
    final secondTransport = _FakeWsTransport();
    final ws2 = EquinoxWsService(
      connector: (uri, {connectTimeout = const Duration(seconds: 6)}) async =>
          secondTransport,
    );
    final engine2 = EquinoxLiveSyncEngine(
      wsService: ws2,
      httpClient: _buildBalanceMockClient(),
      fallbackPollInterval: const Duration(milliseconds: 50),
      addressResolver: (_) async => (primary: 'teqx1dispose', secondary: ''),
    );
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    await engine2.start();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(ws2.isConnected, isTrue);

    engine2.dispose();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(secondTransport.isClosed, isTrue);
    expect(ws2.hasReconnectTimer, isFalse);
    expect(engine2.hasFallbackTimer, isFalse);
  });

  testWidgets(
      'EquinoxWsService skips WebSocket.connect cleanly under mock test HttpOverrides without reconnect loop or pending timers',
      (tester) async {
    final ws = EquinoxWsService();
    await ws.connect(
      rpcUrl: 'http://127.0.0.1:9333',
      address: 'teqx1pendingtimer',
    );
    await tester.pump();

    expect(ws.state, EquinoxWsConnectionState.disconnected);
    expect(ws.hasReconnectTimer, isFalse);
    expect(ws.lastError, contains('WebSocketUnsupportedInTestException'));
    expect(tester.takeException(), isNull);

    await ws.disconnect();
    expect(ws.state, EquinoxWsConnectionState.disconnected);
    expect(ws.hasReconnectTimer, isFalse);

    ws.dispose();
    expect(ws.hasReconnectTimer, isFalse);
  });

  testWidgets(
      'EquinoxWsService cancels cancellable 6s connect Timer immediately on disconnect and dispose',
      (tester) async {
    var cancelledCount = 0;
    Future<EquinoxWsTransport> hangingConnector(
      Uri uri, {
      Duration connectTimeout = const Duration(seconds: 6),
      EquinoxWsCancelToken? cancelToken,
    }) {
      final completer = Completer<EquinoxWsTransport>();
      final timer = Timer(connectTimeout, () {
        if (!completer.isCompleted) {
          completer.completeError(
            TimeoutException('Timed out', connectTimeout),
          );
        }
      });
      cancelToken?.addListener(() {
        cancelledCount += 1;
        timer.cancel();
        if (!completer.isCompleted) {
          completer.completeError(StateError('Cancelled'));
        }
      });
      return completer.future;
    }

    final ws = EquinoxWsService(connector: hangingConnector);
    unawaited(
      ws.connect(
        rpcUrl: 'https://equinox-core.onrender.com',
        address: 'teqx1cancel1',
      ),
    );
    await tester.pump();
    await ws.disconnect();
    expect(cancelledCount, 1);
    expect(ws.hasReconnectTimer, isFalse);

    unawaited(
      ws.connect(
        rpcUrl: 'https://equinox-core.onrender.com',
        address: 'teqx1cancel2',
      ),
    );
    await tester.pump();
    ws.dispose();
    expect(cancelledCount, 2);
    expect(ws.hasReconnectTimer, isFalse);
  });
}
