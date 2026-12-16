import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/services/eqx_ed25519.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';

Uint8List _hexToBytes(String hex) {
  final out = Uint8List(hex.length ~/ 2);
  for (var i = 0; i < out.length; i++) {
    out[i] = int.parse(hex.substring(i * 2, i * 2 + 2), radix: 16);
  }
  return out;
}

String _bytesToHex(List<int> bytes) =>
    bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

void main() {
  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  test('EquinoxEd25519 matches RFC 8032 test vectors 1 and 2', () {
    // RFC 8032 Section 7.1 TEST 1 (empty message)
    final seed1 = _hexToBytes(
      '9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60',
    );
    final pub1 = EquinoxEd25519.publicKeyFromSeed(seed1);
    expect(
      _bytesToHex(pub1),
      'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a',
    );
    final sig1 = EquinoxEd25519.sign(seed1, const <int>[]);
    expect(
      _bytesToHex(sig1),
      'e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155'
      '5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b',
    );

    // RFC 8032 Section 7.1 TEST 2 (1-byte message 0x72)
    final seed2 = _hexToBytes(
      '4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb',
    );
    final pub2 = EquinoxEd25519.publicKeyFromSeed(seed2);
    expect(
      _bytesToHex(pub2),
      '3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c',
    );
    final sig2 = EquinoxEd25519.sign(seed2, const <int>[0x72]);
    expect(
      _bytesToHex(sig2),
      '92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da'
      '085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00',
    );
  });

  test('signed deploy and transfer token RPC params include public_key, signature, nonce and expiry',
      () async {
    final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );
    expect(kp.address, startsWith('eqx'));
    expect(EquinoxEd25519.publicKeyFromSeed(kp.seed32), kp.publicKey);

    final deployParams = EquinoxRpcService.buildSignedDeployTokenParams(
      creator: kp.address,
      name: 'Bengal Coin',
      ticker: 'BGL',
      decimals: 6,
      totalSupply: '500000',
      nonce: 7,
      expiryUnix: 1800000000,
      signingSeed32: kp.seed32,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );
    expect(deployParams['public_key'], hasLength(64));
    expect(deployParams['signature'], hasLength(128));
    expect(deployParams['nonce'], 7);
    expect(deployParams['expiry'], 1800000000);

    final transferParams = EquinoxRpcService.buildSignedTransferTokenParams(
      assetId: 'eqx_asset_0123456789abcdef0123456789abcdef',
      from: kp.address,
      to: kp.address,
      amount: '125000',
      nonce: 8,
      expiryUnix: 1800000000,
      signingSeed32: kp.seed32,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );
    expect(transferParams['public_key'], deployParams['public_key']);
    expect(transferParams['signature'], hasLength(128));
    expect(transferParams['nonce'], 8);
    expect(transferParams['expiry'], 1800000000);

    // Cross-network address must be rejected before RPC
    final testnetKp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    expect(
      () => EquinoxRpcService.buildSignedTransferTokenParams(
        assetId: 'eqx_asset_0123456789abcdef0123456789abcdef',
        from: kp.address,
        to: testnetKp.address,
        amount: '100',
        nonce: 9,
        expiryUnix: 1800000000,
        signingSeed32: kp.seed32,
        networkConfig: EquinoxNetworkConfig.mainnet,
      ),
      throwsFormatException,
    );
  });

  test('EquinoxRpcService sends application/json and signed token RPC payload over HTTP',
      () async {
    final capturedHeaders = <String, String?>{};
    final capturedMethods = <String>[];
    final capturedParams = <Map<String, dynamic>>[];

    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));

    server.listen((req) async {
      capturedHeaders['content-type'] =
          req.headers.contentType?.mimeType;
      capturedHeaders['authorization'] =
          req.headers.value(HttpHeaders.authorizationHeader);
      final body = await utf8.decoder.bind(req).join();
      final decoded = jsonDecode(body) as Map<String, dynamic>;
      capturedMethods.add(decoded['method'] as String);
      capturedParams.add(Map<String, dynamic>.from(decoded['params'] as Map));

      req.response.headers.contentType = ContentType.json;
      if (decoded['method'] == 'eqx_deployToken') {
        req.response.write(jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {'ok': true, 'asset_id': 'eqx_asset_mock'},
        }));
      } else {
        req.response.write(jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {'ok': true},
        }));
      }
      await req.response.close();
    });

    final cfg = EquinoxNetworkConfig.mainnet.copyWithCustomRpc(
      'http://127.0.0.1:${server.port}',
    );
    final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      testMnemonic,
      networkConfig: cfg,
    );
    final rpc = EquinoxRpcService(
      networkConfig: cfg,
      bearerToken: 'test-token-777',
    );

    final deployRes = await rpc.deployToken(
      creator: kp.address,
      name: 'Bengal Coin',
      ticker: 'BGL',
      decimals: 6,
      totalSupply: '500000',
      nonce: 10,
      expiryUnix: 1900000000,
      signingSeed32: kp.seed32,
    );
    expect(deployRes['ok'], isTrue);

    final txRes = await rpc.transferToken(
      assetId: 'eqx_asset_mock',
      from: kp.address,
      to: kp.address,
      amount: '5000',
      nonce: 11,
      expiryUnix: 1900000000,
      signingSeed32: kp.seed32,
    );
    expect(txRes['ok'], isTrue);

    expect(capturedHeaders['content-type'], 'application/json');
    expect(capturedHeaders['authorization'], 'Bearer test-token-777');
    expect(capturedMethods, ['eqx_deployToken', 'eqx_transferToken']);
    expect(capturedParams[0]['public_key'], _bytesToHex(kp.publicKey));
    expect(capturedParams[0]['signature'], hasLength(128));
    expect(capturedParams[1]['public_key'], _bytesToHex(kp.publicKey));
    expect(capturedParams[1]['signature'], hasLength(128));
  });

  test(
      'EquinoxRpcService probes eqx_getNodeStatus, normalizes status fields, and accepts teqx/E on Testnet faucet',
      () async {
    final capturedMethods = <String>[];
    final capturedParams = <dynamic>[];

    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));

    server.listen((req) async {
      final body = await utf8.decoder.bind(req).join();
      final decoded = jsonDecode(body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      capturedMethods.add(method);
      capturedParams.add(decoded['params']);

      req.response.headers.contentType = ContentType.json;
      if (method == 'eqx_getNodeStatus') {
        req.response.write(jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {
            'chain_id': 9333,
            'best_height': 42,
            'active_peers': 3,
            'mempool_tx_count': 1,
            'finalized_height': 40,
            'utxo_count': 19,
          },
        }));
      } else if (method == 'eqx_faucet') {
        req.response.write(jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': {'status': 'ok', 'txid': '0xfaucet', 'chain_id': 9333},
        }));
      } else {
        req.response.write(jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'error': {'code': -32601, 'message': 'Method not found'},
        }));
      }
      await req.response.close();
    });

    final cfg = EquinoxNetworkConfig.testnet.copyWithCustomRpc(
      'http://127.0.0.1:${server.port}',
    );
    final rpc = EquinoxRpcService(networkConfig: cfg);

    expect(await rpc.isNodeOnline(), isTrue);
    final status = await rpc.getNodeStatus();
    expect(status['chain_id'], 9333);
    expect(status['tip_height'], 42);
    expect(status['best_height'], 42);
    expect(status['connected_peers'], 3);
    expect(status['pending_txns'], 1);

    final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      testMnemonic,
      networkConfig: cfg,
    );
    expect(kp.address, startsWith('teqx'));
    final stdAddr = EqxMultiChainVault.deriveStandardEqxAddress(kp.publicKey);
    expect(stdAddr, startsWith('E'));

    final faucetTeqx =
        await rpc.requestTestnetFaucet(recipientAddress: kp.address);
    expect(faucetTeqx['status'], 'ok');
    final faucetStd =
        await rpc.requestTestnetFaucet(recipientAddress: stdAddr);
    expect(faucetStd['status'], 'ok');

    await expectLater(
      rpc.requestTestnetFaucet(
          recipientAddress: 'eqx1mainrecipient000000000000'),
      throwsFormatException,
    );

    expect(
      capturedMethods,
      [
        'eqx_getMetrics',
        'eqx_getChainInfo',
        'eqx_getNodeStatus',
        'eqx_getMetrics',
        'eqx_getChainInfo',
        'eqx_getNodeStatus',
        'eqx_faucet',
        'eqx_faucet',
      ],
    );
  });

  test(
      'sendEquinoxTransfer fetches eqx_getUtxos, signs v2 raw tx with change, and broadcasts via eqx_sendRawTransaction',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final args = call.arguments as Map<Object?, Object?>?;
      final key = args?['key'] as String?;
      switch (call.method) {
        case 'read':
          return key == null ? null : storedValues[key];
        case 'write':
          if (key != null) {
            storedValues[key] = args?['value'] as String? ?? '';
          }
          return null;
        case 'delete':
          if (key != null) storedValues.remove(key);
          return null;
        default:
          return null;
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
    final senderKp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final recipientAddrs = await EqxMultiChainVault.deriveAddresses(
      'zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong',
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final senderH160 = EqxMultiChainVault.decodeEquinoxAddressHash160(
      senderKp.address,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final stdH160 = EqxMultiChainVault.decodeEquinoxAddressHash160(
      EqxMultiChainVault.deriveStandardEqxAddress(senderKp.publicKey),
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    expect(senderH160, stdH160);

    final methods = <String>[];
    String? capturedRawHex;
    final mockClient = MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      methods.add(method);
      if (method == 'eqx_getUtxos') {
        expect((decoded['params'] as List).first, senderKp.address);
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': [
              {
                'txid':
                    '1111111111111111111111111111111111111111111111111111111111111111',
                'vout': 0,
                'value_atomic': '1000000000',
              },
              {
                'txid':
                    '2222222222222222222222222222222222222222222222222222222222222222',
                'vout': 1,
                'value_atomic': '1000000000',
              },
            ],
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
      if (method == 'eqx_sendRawTransaction') {
        capturedRawHex = (decoded['params'] as List).first as String;
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {
              'status': 'accepted_in_mempool',
              'txid':
                  'abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789',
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

    final rpc = EquinoxRpcService(
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: mockClient,
    );
    final sendRes = await rpc.sendEquinoxTransfer(
      recipientAddressOrHandle: recipientAddrs.eqxAddress,
      amountAtomic: BigInt.from(1500000000), // 15.0 tEQX
    );

    expect(methods, ['eqx_getUtxos', 'eqx_getFeeEstimate', 'eqx_sendRawTransaction']);
    expect(
      sendRes.txid,
      'abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789',
    );
    expect(sendRes.feeAtomic, BigInt.from(1000));
    expect(sendRes.sentAtomic, BigInt.from(1500000000));
    expect(sendRes.changeAtomic, BigInt.from(499999000));
    expect(sendRes.changeAddress, senderKp.address);
    expect(capturedRawHex, startsWith('0x02'));
    // 2 inputs * 133 + 2 outputs * 38 + 13 header/counts = 355 bytes => 712 hex chars + '0x'
    expect(capturedRawHex!.length, 2 + (355 * 2));
  });
}
