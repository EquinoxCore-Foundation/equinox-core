import 'package:equinox_super_wallet/eqx_easy_pay_sheet.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/eqx_pos_pay_any_coin.dart';
import 'package:equinox_super_wallet/eqx_v2_rpc_sheet.dart';
import 'package:equinox_super_wallet/main.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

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
    expect(controller.chainId, 19333);
    expect(controller.chainIdHex, '0x4b85');
    expect(controller.rpcUrl, 'http://127.0.0.1:19333');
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
    expect(controller.chainId, 19333);
    expect(controller.rpcUrl, 'http://127.0.0.1:19333');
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
    expect(testnetAddrs.chainId, 19333);
    expect(testnetAddrs.addressPrefix, 'teqx');

    // EVM and Bitcoin addresses remain identical and unmodified.
    expect(mainnetAddrs.evmAddress, testnetAddrs.evmAddress);
    expect(mainnetAddrs.bitcoinAddress, testnetAddrs.bitcoinAddress);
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
    expect(find.textContaining('http://127.0.0.1:19333'), findsWidgets);

    await NetworkController.instance.switchNetwork(EquinoxNetwork.mainnet);
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.byKey(const ValueKey('rpc-testnet-faucet-btn')), findsNothing);
    expect(find.textContaining('http://127.0.0.1:9333'), findsWidgets);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });
}
