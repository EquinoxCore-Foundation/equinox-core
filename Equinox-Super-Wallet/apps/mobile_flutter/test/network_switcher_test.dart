import 'dart:convert';

import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_easy_pay_sheet.dart';
import 'package:equinox_super_wallet/eqx_launchpad_tab.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/eqx_pos_pay_any_coin.dart';
import 'package:equinox_super_wallet/eqx_v2_rpc_sheet.dart';
import 'package:equinox_super_wallet/main.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  const storageChannel =
      MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
  late Map<String, String> storedValues;

  setUp(() {
    storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>?;
      final key = arguments?['key'] as String?;
      switch (call.method) {
        case 'read':
          return key == null ? null : storedValues[key];
        case 'write':
          if (key != null) {
            storedValues[key] = arguments?['value'] as String? ?? '';
          }
          return null;
        case 'delete':
          if (key != null) {
            storedValues.remove(key);
          }
          return null;
        case 'deleteAll':
          storedValues.clear();
          return null;
        default:
          return null;
      }
    });
    NetworkController.instance.resetForTesting(
      backgroundPollingEnabled: false,
    );
    PosTransactionHistory.clear();
  });

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, null);
    NetworkController.instance.resetForTesting(
      backgroundPollingEnabled: false,
    );
    PosTransactionHistory.clear();
    EqxMultiChainVault.lockVault();
  });

  test(
      'switching between Mainnet and Testnet updates chainId, rpcUrl, '
      'addressPrefix, faucetEnabled, and clears caches', () async {
    final controller = NetworkController.instance;
    await controller.initialize();

    // Defaults to Testnet during testing.
    expect(controller.activeNetwork, EquinoxNetwork.testnet);
    expect(controller.chainId, 9333);
    expect(controller.chainIdHex, '0x2475');
    expect(controller.rpcUrl, 'https://equinox-core.onrender.com');
    expect(controller.addressPrefix, 'teqx');
    expect(controller.symbol, 'tEQX');
    expect(controller.faucetEnabled, isTrue);

    // Populate session caches and verify switching clears them immediately.
    controller.updateSessionCaches(
      balances: [
        {'symbol': 'tEQX', 'balance': '50.0'},
      ],
      utxos: [
        {'txid': '0xabc', 'vout': 0},
      ],
      transactions: [
        {'txid': '0xdef'},
      ],
    );
    expect(controller.cachedBalances, hasLength(1));
    expect(controller.cachedUtxos, hasLength(1));
    expect(controller.cachedTransactions, hasLength(1));

    await controller.switchNetwork(EquinoxNetwork.mainnet);

    expect(controller.activeNetwork, EquinoxNetwork.mainnet);
    expect(controller.chainId, 9333);
    expect(controller.chainIdHex, '0x2475');
    expect(controller.rpcUrl, 'http://127.0.0.1:9333');
    expect(controller.addressPrefix, 'eqx');
    expect(controller.symbol, 'EQX');
    expect(controller.faucetEnabled, isFalse);
    expect(controller.cachedBalances, isEmpty);
    expect(controller.cachedUtxos, isEmpty);
    expect(controller.cachedTransactions, isEmpty);
    expect(storedValues['eqx_active_network_v1'], 'mainnet');

    // Custom RPC override is scoped per network.
    await controller.setCustomRpcUrl(
      EquinoxNetwork.mainnet,
      'http://10.0.2.2:9333',
    );
    expect(controller.rpcUrl, 'http://10.0.2.2:9333');

    await controller.switchNetwork(EquinoxNetwork.testnet);
    expect(controller.chainId, 9333);
    expect(controller.chainIdHex, '0x2475');
    expect(controller.rpcUrl, 'https://equinox-core.onrender.com');
    expect(controller.addressPrefix, 'teqx');
    expect(controller.faucetEnabled, isTrue);

    // Re-initialize from persisted storage restores saved network & custom RPC.
    await controller.switchNetwork(EquinoxNetwork.mainnet);
    controller.resetForTesting(network: EquinoxNetwork.testnet);
    await controller.initialize();
    expect(controller.activeNetwork, EquinoxNetwork.mainnet);
    expect(controller.rpcUrl, 'http://10.0.2.2:9333');
  });

  test('Mainnet strictly disables faucet and rejects teqx... recipient addresses',
      () async {
    final controller = NetworkController.instance;
    await controller.switchNetwork(EquinoxNetwork.mainnet);

    expect(controller.faucetEnabled, isFalse);
    expect(EquinoxNetworkConfig.mainnet.faucetEnabled, isFalse);
    expect(
      controller.validateRecipientAddress('teqx1testrecipient000000000000'),
      isNotNull,
    );
    expect(
      controller.validateRecipientAddress('eqx1mainrecipient000000000000'),
      isNull,
    );
    expect(
      controller.validateRecipientAddress('E1mainstandardrecipient000000'),
      isNull,
    );

    final rpc = EquinoxRpcService(networkConfig: controller.config);
    await expectLater(
      rpc.requestTestnetFaucet(
        recipientAddress: 'teqx1testrecipient000000000000',
      ),
      throwsStateError,
    );
    await expectLater(
      rpc.requestTestnetFaucet(
        recipientAddress: 'eqx1mainrecipient000000000000',
      ),
      throwsStateError,
    );

    await EqxMultiChainVault.createVault(
      mnemonic: testMnemonic,
      password: 'correct-horse-battery',
    );
    addTearDown(EqxMultiChainVault.lockVault);

    await expectLater(
      EqxMultiChainVault.prepareSignedEquinoxTransfer(
        toAddress: 'teqx1testrecipient000000000000',
        amountAtomic: 100000000,
        nonce: 1,
        networkConfig: controller.config,
      ),
      throwsFormatException,
    );

    final signedPayload = await EqxMultiChainVault.prepareSignedEquinoxTransfer(
      toAddress: 'eqx1mainrecipient000000000000',
      amountAtomic: 100000000,
      nonce: 1,
      networkConfig: controller.config,
    );
    expect(signedPayload['chain_id'], 9333);
    expect(signedPayload['address_prefix'], 'eqx');
  });

  test('Testnet strictly rejects eqx... recipient addresses', () async {
    final controller = NetworkController.instance;
    await controller.switchNetwork(EquinoxNetwork.testnet);

    expect(controller.faucetEnabled, isTrue);
    expect(
      controller.validateRecipientAddress('eqx1mainrecipient000000000000'),
      isNotNull,
    );
    expect(
      controller.validateRecipientAddress('teqx1testrecipient000000000000'),
      isNull,
    );
    expect(
      controller.validateRecipientAddress('E1teststandardrecipient000000'),
      isNull,
    );

    await expectLater(
      EqxMultiChainVault.prepareSignedEquinoxTransfer(
        toAddress: 'eqx1mainrecipient000000000000',
        amountAtomic: 100000000,
        nonce: 2,
        networkConfig: controller.config,
      ),
      throwsFormatException,
    );
  });

  test('vault address derivation respects active network prefix and chainId',
      () async {
    final mainnetAddrs = await EqxMultiChainVault.deriveAddresses(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );
    final testnetAddrs = await EqxMultiChainVault.deriveAddresses(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );

    expect(mainnetAddrs.eqxAddress, startsWith('eqx'));
    expect(mainnetAddrs.chainId, 9333);
    expect(mainnetAddrs.addressPrefix, 'eqx');

    expect(testnetAddrs.eqxAddress, startsWith('teqx'));
    expect(testnetAddrs.chainId, 9333);
    expect(testnetAddrs.addressPrefix, 'teqx');

    // EVM and Bitcoin addresses remain identical and unmodified.
    expect(mainnetAddrs.evmAddress, testnetAddrs.evmAddress);
    expect(mainnetAddrs.bitcoinAddress, testnetAddrs.bitcoinAddress);
  });

  test(
      'shared chain ID 9333/0x2475 preserves Mainnet selection and HTTPS RPC label',
      () async {
    final controller = NetworkController.instance;
    await controller.switchNetwork(EquinoxNetwork.mainnet);
    await controller.switchByChainId('0x2475');
    expect(controller.activeNetwork, EquinoxNetwork.mainnet);

    await controller.setCustomRpcUrl(
      EquinoxNetwork.testnet,
      'https://equinox-node.onrender.com',
    );
    await controller.switchNetwork(EquinoxNetwork.testnet);
    expect(controller.config.rpcEndpointLabel, 'RPC HTTPS');
    expect(
      NetworkController.defaultRpcConnectTimeout,
      const Duration(seconds: 25),
    );
    expect(
      NetworkController.defaultRpcRequestTimeout,
      const Duration(seconds: 25),
    );
    expect(
      EquinoxNetworkConfig.normalizeRpcUrl(
        'equinox-core.onrender.com/',
        fallback: EquinoxNetworkConfig.testnet.defaultRpcUrl,
      ),
      'https://equinox-core.onrender.com',
    );
  });

  test(
      'NetworkController Save RPC refreshes global health state via eqx_getMetrics / eqx_getChainInfo without optional Launchpad methods',
      () async {
    final seenUrls = <String>[];
    final mockClient = MockClient((req) async {
      seenUrls.add(req.url.toString());
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      if (method == 'eqx_getMetrics') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'error': {'code': -32601, 'message': 'Try chain info'},
          }),
          200,
        );
      }
      if (method == 'eqx_getChainInfo') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'chain_id': 9333,
              'best_height': 77,
              'active_peers': 2,
              'mempool_tx_count': 0,
            },
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }),
        200,
      );
    });

    final controller = NetworkController.instance;
    controller.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
    await controller.setCustomRpcUrl(
      EquinoxNetwork.testnet,
      'https://custom-rpc.example:19333',
    );
    expect(controller.rpcUrl, 'https://custom-rpc.example:19333');
    final ok = await controller.refreshNodeHealth(httpClient: mockClient);
    expect(ok, isTrue);
    expect(controller.nodeOnline, isTrue);
    expect(controller.liveChainId, 9333);
    expect(controller.liveTipHeight, 77);
    expect(seenUrls, everyElement('https://custom-rpc.example:19333'));
  });

  testWidgets(
      'EasyPay address guard rejects cross-network addresses in Mainnet and Testnet',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(420, 860));

    await NetworkController.instance.switchNetwork(EquinoxNetwork.mainnet);
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: EqxEasyPaySheet(initialAsset: 'EQX')),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));

    await tester.enterText(
      find.byKey(const ValueKey('easy-pay-recipient-input')),
      'teqx1crossnetworkrecipient123',
    );
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.byKey(const ValueKey('easy-pay-prefix-error')), findsOneWidget);
    expect(
      find.textContaining(
        'Rejected Testnet address (teqx...) on Equinox Mainnet',
      ),
      findsOneWidget,
    );

    // Switching to Testnet accepts teqx... and rejects eqx...
    await NetworkController.instance.switchNetwork(EquinoxNetwork.testnet);
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.byKey(const ValueKey('easy-pay-prefix-error')), findsNothing);
    expect(find.text('TESTNET MODE — No Real Value'), findsOneWidget);

    await tester.enterText(
      find.byKey(const ValueKey('easy-pay-recipient-input')),
      'eqx1crossnetworkrecipient123',
    );
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.byKey(const ValueKey('easy-pay-prefix-error')), findsOneWidget);
    expect(
      find.textContaining(
        'Rejected Mainnet address (eqx...) on Equinox Testnet',
      ),
      findsOneWidget,
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'UI network switcher toggles Testnet banner, hides faucet on Mainnet, '
      'and has no overflow', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 720));

    await NetworkController.instance.switchNetwork(EquinoxNetwork.testnet);
    await tester.pumpWidget(
      MaterialApp(
        home: EquinoxCleanShell(
          vaultName: 'Main Vault',
          vaultAddress: '',
          onSignOut: () {},
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(tester.takeException(), isNull);

    // Testnet banner and faucet button are visible on Testnet.
    expect(find.byKey(const ValueKey('testnet-mode-banner')), findsOneWidget);
    expect(find.text('TESTNET MODE — No Real Value'), findsOneWidget);
    expect(find.byKey(const ValueKey('wallet-testnet-faucet-btn')), findsOneWidget);

    // Switch to Mainnet via the top header NetworkSwitcherPill.
    await tester.tap(find.byKey(const ValueKey('network-switcher-pill')).first);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));
    await tester.tap(find.text('Equinox Mainnet').last);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));

    expect(NetworkController.instance.activeNetwork, EquinoxNetwork.mainnet);
    expect(find.byKey(const ValueKey('testnet-mode-banner')), findsNothing);
    expect(find.byKey(const ValueKey('wallet-testnet-faucet-btn')), findsNothing);
    expect(tester.takeException(), isNull);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'RPC console updates endpoint and hides Testnet faucet on Mainnet',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(450, 900));

    await NetworkController.instance.switchNetwork(EquinoxNetwork.testnet);
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: EqxV2UtilitySheet(initialTab: 2),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.byKey(const ValueKey('rpc-testnet-faucet-btn')), findsOneWidget);
    expect(find.textContaining('https://equinox-core.onrender.com'), findsWidgets);
    expect(find.textContaining('Localhost (:19333)'), findsOneWidget);

    await NetworkController.instance.switchNetwork(EquinoxNetwork.mainnet);
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.byKey(const ValueKey('rpc-testnet-faucet-btn')), findsNothing);
    expect(find.textContaining('http://127.0.0.1:9333'), findsWidgets);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'Dashboard and Launchpad display green Online badge with live Chain ID and Block Height when node returns metrics without eqx_listTokens',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(450, 900));

    final mockClient = MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      if (method == 'eqx_getMetrics' || method == 'eqx_getChainInfo') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'chain_id': 9333,
              'tip_height': 128,
              'best_height': 128,
              'connected_peers': 4,
              'pending_txns': 1,
              'utxo_count': 12,
            },
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }),
        200,
      );
    });

    final controller = NetworkController.instance;
    controller.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
    await controller.setCustomRpcUrl(
      EquinoxNetwork.testnet,
      'https://equinox-core.onrender.com',
    );
    await controller.refreshNodeHealth(httpClient: mockClient);

    await tester.pumpWidget(
      MaterialApp(
        home: EquinoxCleanShell(
          vaultName: 'Main Vault',
          vaultAddress: '',
          onSignOut: () {},
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('Online • Chain 9333 • #128'), findsOneWidget);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: EqxLaunchpadTab()),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Online • Chain 9333 • #128'), findsOneWidget);
    expect(find.text('Equinox Node Offline'), findsNothing);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'Dashboard displays live tEQX balance and refreshes when faucet notification fires',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(450, 900));

    var balanceAtomic = 0;
    final mockClient = MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      if (method == 'eqx_getBalance') {
        final whole = balanceAtomic ~/ 100000000;
        final frac = (balanceAtomic % 100000000).toString().padLeft(8, '0');
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'address': (decoded['params'] as List).first,
              'balance_atomic': '$balanceAtomic',
              'balance_eqx': '$whole.$frac',
            },
          }),
          200,
        );
      }
      if (method == 'eqx_getMetrics') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {'chain_id': 9333, 'tip_height': 12},
          }),
          200,
        );
      }
      if (method == 'eqx_faucet') {
        balanceAtomic += 1000000000;
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {'ok': true, 'amount_eqx': '10.00000000'},
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }),
        200,
      );
    });

    await EqxMultiChainVault.createVault(
      mnemonic: testMnemonic,
      password: 'correct-horse-battery',
    );

    final controller = NetworkController.instance;
    controller.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: EqxCleanWalletTab(eqxHttpClient: mockClient)),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    final dualUnitFinder = find.byKey(const ValueKey('dashboard-dual-unit-eqx'));
    expect(dualUnitFinder, findsOneWidget);
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('0.00000000 tEQX ('),
    );

    // Simulate a faucet claim via RPC console / notifyBalanceUpdated.
    balanceAtomic = 1000000000;
    controller.notifyBalanceUpdated();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('10.00000000 tEQX ('),
    );
    expect(find.text('0.00000000 tEQX (0 teqi)'), findsNothing);

    // Claim directly from the Dashboard Testnet Faucet button.
    final faucetBtn = find.byKey(const ValueKey('wallet-testnet-faucet-btn'));
    await tester.ensureVisible(faucetBtn);
    await tester.pumpAndSettle();
    await tester.tap(faucetBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('20.00000000 tEQX ('),
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'Claiming Testnet tEQX Faucet from EqxV2UtilitySheet auto-refreshes Dashboard balance on close',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(450, 900));

    var balanceAtomic = 0;
    final mockClient = MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      if (method == 'eqx_getBalance') {
        final whole = balanceAtomic ~/ 100000000;
        final frac = (balanceAtomic % 100000000).toString().padLeft(8, '0');
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'balance_atomic': '$balanceAtomic',
              'balance_eqx': '$whole.$frac',
              'spendable_atomic': balanceAtomic,
              'spendable_eqx': '$whole.$frac',
              'total_atomic': balanceAtomic,
              'utxo_count': balanceAtomic > 0 ? 2 : 0,
            },
          }),
          200,
        );
      }
      if (method == 'eqx_getMetrics') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {'chain_id': 9333, 'tip_height': 24},
          }),
          200,
        );
      }
      if (method == 'eqx_faucet') {
        balanceAtomic = 2000000000;
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'ok': true,
              'status': 'ok',
              'amount_eqx': '20.00000000',
              'txid': '0xfaucet20',
            },
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }),
        200,
      );
    });

    await EqxMultiChainVault.createVault(
      mnemonic: testMnemonic,
      password: 'correct-horse-battery',
    );

    final controller = NetworkController.instance;
    controller.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Stack(
            children: [
              EqxCleanWalletTab(eqxHttpClient: mockClient),
              Builder(
                builder: (ctx) => Align(
                  alignment: Alignment.bottomRight,
                  child: TextButton(
                    key: const ValueKey('open-rpc-sheet-test-btn'),
                    onPressed: () {
                      showModalBottomSheet<void>(
                        context: ctx,
                        isScrollControlled: true,
                        builder: (_) => EqxV2UtilitySheet(
                          initialTab: 2,
                          httpClient: mockClient,
                        ),
                      );
                    },
                    child: const Text('Open RPC'),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    final dualUnitFinder = find.byKey(const ValueKey('dashboard-dual-unit-eqx'));
    expect(dualUnitFinder, findsOneWidget);
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('0.00000000 tEQX ('),
    );

    await tester.tap(find.byKey(const ValueKey('open-rpc-sheet-test-btn')));
    await tester.pumpAndSettle();

    final faucetBtn = find.byKey(const ValueKey('rpc-testnet-faucet-btn'));
    await tester.ensureVisible(faucetBtn);
    await tester.pumpAndSettle();
    await tester.tap(faucetBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));

    // Close the RPC sheet popup and verify Dashboard already reflects 20.00000000.
    Navigator.of(tester.element(faucetBtn)).pop();
    await tester.pumpAndSettle();
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('20.00000000 tEQX ('),
    );
    expect(find.text('0.00000000 tEQX (0 teqi)'), findsNothing);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  testWidgets(
      'Dashboard Send flow and Easy Pay & Split broadcast live Testnet tEQX, show TXID, and refresh Dashboard balance',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(450, 900));

    var balanceAtomic = 2000000000; // 20.00000000 tEQX
    const txidReturned =
        'fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210';
    final recipientAddrs = await EqxMultiChainVault.deriveAddresses(
      'zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong',
      networkConfig: EquinoxNetworkConfig.testnet,
    );

    final mockClient = MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      if (method == 'eqx_getBalance') {
        final whole = balanceAtomic ~/ 100000000;
        final frac = (balanceAtomic % 100000000).toString().padLeft(8, '0');
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'balance_atomic': '$balanceAtomic',
              'balance_eqx': '$whole.$frac',
              'spendable_atomic': balanceAtomic,
              'spendable_eqx': '$whole.$frac',
              'total_atomic': balanceAtomic,
            },
          }),
          200,
        );
      }
      if (method == 'eqx_getMetrics') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {'chain_id': 9333, 'tip_height': 40},
          }),
          200,
        );
      }
      if (method == 'eqx_getFeeEstimate') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'standard_fee_atomic': 1000,
              'fast_fee_atomic': 2000,
              'min_relay_fee_atomic': 1000,
            },
          }),
          200,
        );
      }
      if (method == 'eqx_getUtxos') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': [
              {
                'txid':
                    'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
                'vout': 0,
                'value_atomic': '$balanceAtomic',
              },
            ],
          }),
          200,
        );
      }
      if (method == 'eqx_sendRawTransaction') {
        balanceAtomic = 1499999000; // 20 - 5 - 0.00001 fee = 14.99999000 tEQX
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'status': 'accepted_in_mempool',
              'txid': txidReturned,
              'fee_atomic': 1000,
            },
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }),
        200,
      );
    });

    await EqxMultiChainVault.createVault(
      mnemonic: testMnemonic,
      password: 'correct-horse-battery',
    );

    final controller = NetworkController.instance;
    controller.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: EqxCleanWalletTab(eqxHttpClient: mockClient)),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    final dualUnitFinder = find.byKey(const ValueKey('dashboard-dual-unit-eqx'));
    expect(dualUnitFinder, findsOneWidget);
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('20.00000000 tEQX ('),
    );

    // Open Dashboard Send sheet (defaults to tEQX on Testnet).
    final sendBtn = find.byKey(const ValueKey('hero-quick-Send'));
    await tester.ensureVisible(sendBtn);
    await tester.pumpAndSettle();
    await tester.tap(sendBtn);
    await tester.pumpAndSettle();

    expect(find.text('Send unavailable — preview only'), findsNothing);
    expect(find.text('Estimated Network Fee'), findsOneWidget);
    expect(find.text('0.00001000 tEQX (1,000 teqi)'), findsOneWidget);
    expect(find.text('Send tEQX'), findsOneWidget);

    // Enter recipient & amount and broadcast live transaction.
    await tester.enterText(
      find.byKey(const ValueKey('easy-pay-recipient-input')),
      recipientAddrs.eqxAddress,
    );
    await tester.enterText(
      find.byKey(const ValueKey('easy-pay-amount-input')),
      '5',
    );
    await tester.pump();

    final submitBtn = find.byKey(const ValueKey('easy-pay-submit-btn'));
    await tester.ensureVisible(submitBtn);
    await tester.pumpAndSettle();
    await tester.tap(submitBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.byKey(const ValueKey('easy-pay-send-confirmation')),
        findsOneWidget);
    expect(find.textContaining(txidReturned), findsWidgets);

    // Close Send sheet and confirm Dashboard already displays updated 14.99999000 tEQX balance.
    Navigator.of(tester.element(submitBtn)).pop();
    await tester.pumpAndSettle();
    expect(
      tester.widget<Text>(dualUnitFinder).data,
      startsWith('14.99999000 tEQX ('),
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });
}
