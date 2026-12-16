import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  test('generated recovery phrases are valid 12-word BIP-39 mnemonics', () {
    final mnemonic = EqxMultiChainVault.generateNewMnemonic();

    expect(mnemonic.split(' '), hasLength(12));
    expect(EqxMultiChainVault.isValidMnemonic(mnemonic), isTrue);
  });

  test('invalid words and invalid BIP-39 checksums are rejected', () {
    expect(
      EqxMultiChainVault.isValidMnemonic(
        'horizon vertex zephyr nebula equinox quantum cipher sovereign '
        'ledger orbit velvet prism',
      ),
      isFalse,
    );
    expect(
      EqxMultiChainVault.isValidMnemonic(
        'abandon abandon abandon abandon abandon abandon abandon abandon '
        'abandon abandon abandon abandon',
      ),
      isFalse,
    );
  });

  test('mnemonic input normalizes whitespace and case', () {
    expect(
      EqxMultiChainVault.normalizeMnemonic(
        '  ABANDON\tabandon\nabandon abandon abandon abandon abandon '
        'abandon abandon abandon abandon about ',
      ),
      testMnemonic,
    );
    expect(
      EqxMultiChainVault.isValidMnemonic(
        '  ABANDON\tabandon\nabandon abandon abandon abandon abandon '
        'abandon abandon abandon abandon about ',
      ),
      isTrue,
    );
  });

  test('encrypted vault only decrypts with the exact password', () {
    final encrypted = EqxMultiChainVault.encryptMnemonic(
      testMnemonic,
      'correct-horse-battery',
    );

    expect(encrypted.values, isNot(contains(testMnemonic)));
    expect(
      EqxMultiChainVault.decryptMnemonic(encrypted, 'correct-horse-battery'),
      testMnemonic,
    );
    expect(
      () => EqxMultiChainVault.decryptMnemonic(
        encrypted,
        'incorrect-horse-battery',
      ),
      throwsA(isA<WalletUnlockException>()),
    );
    expect(
      () => EqxMultiChainVault.encryptMnemonic(testMnemonic, 'short'),
      throwsArgumentError,
    );
  });

  test('vault unlock rejects an incorrect password', () async {
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>;
      final key = arguments['key'] as String;
      switch (call.method) {
        case 'read':
          return storedValues[key];
        case 'write':
          storedValues[key] = arguments['value'] as String;
          return null;
        case 'delete':
          storedValues.remove(key);
          return null;
        default:
          throw MissingPluginException('Unexpected secure-storage method');
      }
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
      EqxMultiChainVault.lockVault();
    });

    await EqxMultiChainVault.createVault(
      mnemonic: testMnemonic,
      password: 'correct-horse-battery',
    );
    expect(storedValues.keys, ['eqx_sovereign_encrypted_vault_v1']);
    expect(storedValues.values.single.contains(testMnemonic), isFalse);
    EqxMultiChainVault.lockVault();

    await expectLater(
      EqxMultiChainVault.unlockVault('incorrect-horse-battery'),
      throwsA(isA<WalletUnlockException>()),
    );
    expect(EqxMultiChainVault.isUnlocked, isFalse);
    expect(
      await EqxMultiChainVault.unlockVault('correct-horse-battery'),
      testMnemonic,
    );
    expect(await EqxMultiChainVault.requireUnlockedSeed(), testMnemonic);
  });

  test('derives the BIP-84 native SegWit address', () async {
    final addresses = await EqxMultiChainVault.deriveAddresses(testMnemonic);

    expect(
      addresses.bitcoinAddress,
      'bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu',
    );
  });

  test('derives the standard MetaMask BIP-44 EVM address', () async {
    final addresses = await EqxMultiChainVault.deriveAddresses(testMnemonic);

    expect(addresses.evmAddress, '0x9858EfFD232B4033E47d90003D41EC34EcaEda94');
  });

  test(
      'fetchEqxBalance parses balance_eqx, spendable_eqx/atomic schemas, and falls back to standard E... address when teqx... reports zero',
      () async {
    final testnetAddrs = await EqxMultiChainVault.deriveAddresses(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    expect(testnetAddrs.eqxAddress, startsWith('teqx'));
    expect(testnetAddrs.standardEqxAddress, startsWith('E'));

    // 1. Standard balance_eqx response on teqx...
    final directClient = MockClient((req) async {
      final body = jsonDecode(req.body) as Map<String, dynamic>;
      expect(body['method'], 'eqx_getBalance');
      final queried = (body['params'] as List).first as String;
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': body['id'],
          'result': {
            'address': queried,
            'balance_eqx': '10.00000000',
            'balance_atomic': '1000000000',
          },
        }),
        200,
      );
    });
    final directBal = await EqxMultiChainVault.fetchEqxBalance(
      testnetAddrs,
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: directClient,
    );
    expect(directBal.symbol, 'tEQX');
    expect(directBal.balance, '10.00000000');
    expect(directBal.address, testnetAddrs.eqxAddress);

    // 2. Fallback to standard E... address when teqx... returns 0.00000000
    //    and node returns spendable_eqx / spendable_atomic schema.
    final queriedAddresses = <String>[];
    final fallbackClient = MockClient((req) async {
      final body = jsonDecode(req.body) as Map<String, dynamic>;
      final queried = (body['params'] as List).first as String;
      queriedAddresses.add(queried);
      if (queried == testnetAddrs.eqxAddress) {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': body['id'],
            'result': {
              'address': queried,
              'balance_eqx': '0.00000000',
              'balance_atomic': '0',
            },
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': body['id'],
          'result': {
            'address': queried,
            'spendable_eqx': '25.50000000',
            'spendable_atomic': 2550000000,
          },
        }),
        200,
      );
    });
    final fallbackBal = await EqxMultiChainVault.fetchEqxBalance(
      testnetAddrs,
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: fallbackClient,
    );
    expect(
      queriedAddresses,
      [testnetAddrs.eqxAddress, testnetAddrs.standardEqxAddress],
    );
    expect(fallbackBal.balance, '25.50000000');

    // 3. Atomic-only response formats cleanly to 8 decimals.
    final atomicClient = MockClient((req) async {
      final body = jsonDecode(req.body) as Map<String, dynamic>;
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': body['id'],
          'result': {
            'total_atomic': '123456789',
          },
        }),
        200,
      );
    });
    final atomicBal = await EqxMultiChainVault.fetchEqxBalance(
      testnetAddrs,
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: atomicClient,
    );
    expect(atomicBal.balance, '1.23456789');

    // 4. Live Render node payload combining String and num atomic/eqx fields.
    final liveNodeClient = MockClient((req) async {
      final body = jsonDecode(req.body) as Map<String, dynamic>;
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': body['id'],
          'result': {
            'balance_atomic': '2000000000',
            'balance_eqx': '20.00000000',
            'spendable_atomic': 2000000000,
            'spendable_eqx': '20.00000000',
            'total_atomic': 2000000000,
            'utxo_count': 2,
          },
        }),
        200,
      );
    });
    final liveBal = await EqxMultiChainVault.fetchEqxBalance(
      testnetAddrs,
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: liveNodeClient,
    );
    expect(liveBal.balance, '20.00000000');

    final rpcService = EquinoxRpcService(
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: liveNodeClient,
    );
    final rpcBal = await rpcService.getBalance(testnetAddrs.eqxAddress);
    expect(rpcBal['balance_eqx'], '20.00000000');

    // 5. EquinoxRpcService.parseBalanceEqx handles numeric and string variants.
    expect(
      EquinoxRpcService.parseBalanceEqx({'balance_atomic': 2000000000}),
      '20.00000000',
    );
    expect(
      EquinoxRpcService.parseBalanceEqx({'spendable_atomic': '2000000000'}),
      '20.00000000',
    );
    expect(
      EquinoxRpcService.parseBalanceEqx({'total_atomic': 2000000000.0}),
      '20.00000000',
    );
    expect(
      EquinoxRpcService.parseBalanceEqx({'balance_eqx': 20}),
      '20.00000000',
    );
    expect(
      EquinoxRpcService.parseBalanceEqx({'spendable_eqx': 12.5}),
      '12.50000000',
    );
    expect(
      EquinoxRpcService.parseBalanceEqx({
        'balance_eqx': '0.00000000',
        'spendable_atomic': 2000000000,
      }),
      '20.00000000',
    );
  });

  test(
      'exact live node eqx_getBalance JSON payload parses to 20.0 EQX (20.00000000)',
      () async {
    const rawJsonResponse = '{"jsonrpc":"2.0","id":1,"result":'
        '{"balance_atomic": "2000000000", "balance_eqx": "20.00000000", '
        '"spendable_atomic": 2000000000, "spendable_eqx": "20.00000000", '
        '"total_atomic": 2000000000, "utxo_count": 2}}';

    final decoded = jsonDecode(rawJsonResponse) as Map<String, dynamic>;
    final result = decoded['result'] as Map<String, dynamic>;
    final parsed = EquinoxRpcService.parseBalanceEqx(result);
    expect(parsed, '20.00000000');
    expect(double.parse(parsed!), 20.0);

    final testnetAddrs = await EqxMultiChainVault.deriveAddresses(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final mockClient = MockClient((_) async => http.Response(rawJsonResponse, 200));
    final chainBalance = await EqxMultiChainVault.fetchEqxBalance(
      testnetAddrs,
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: mockClient,
    );
    expect(chainBalance.balance, '20.00000000');
    expect(double.parse(chainBalance.balance), 20.0);
  });
}
