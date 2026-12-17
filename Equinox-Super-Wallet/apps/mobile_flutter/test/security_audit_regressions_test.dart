import 'dart:convert';

import 'package:equinox_super_wallet/services/equinox_intent_service.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('parseBalanceEqx prefers spendable_atomic over higher total_atomic', () {
    final parsed = EquinoxRpcService.parseBalanceEqx({
      'spendable_atomic': '150000000',
      'balance_atomic': '150000000',
      'total_atomic': '999900000000',
    });
    expect(parsed, '1.50000000');
  });

  test('getUtxos deduplicates duplicate (txid, vout) entries from RPC', () async {
    final mockClient = MockClient((_) async {
      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': 1,
          'result': {
            'utxos': [
              {
                'txid': 'AA' * 32,
                'vout': 0,
                'value_atomic': '500000000',
              },
              {
                'txid': 'aa' * 32,
                'vout': 0,
                'value_atomic': '500000000',
              },
              {
                'txid': 'aa' * 32,
                'vout': 1,
                'value_atomic': '250000000',
              },
            ],
          },
        }),
        200,
      );
    });

    final rpc = EquinoxRpcService(
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: mockClient,
    );
    final utxos = await rpc.getUtxos('teqx1example');
    expect(utxos, hasLength(2));
    expect(utxos[0].vout, 0);
    expect(utxos[1].vout, 1);
  });

  test('normalizeRpcUrl upgrades remote http to https and blocks @ userinfo bypass', () {
    const fallback = 'https://equinox-core.onrender.com';
    expect(
      EquinoxNetworkConfig.normalizeRpcUrl(
        'http://remote-node.example:9333',
        fallback: fallback,
      ),
      'https://remote-node.example:9333',
    );
    expect(
      EquinoxNetworkConfig.normalizeRpcUrl(
        'http://127.0.0.1:@attacker.example:9333',
        fallback: fallback,
      ),
      fallback,
    );
    expect(
      EquinoxNetworkConfig.normalizeRpcUrl(
        'http://127.0.0.1:9333',
        fallback: fallback,
      ),
      'http://127.0.0.1:9333',
    );
  });

  test('equinox:// deep link does not silently switch Testnet to Mainnet', () async {
    final ctrl = NetworkController.instance;
    ctrl.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
    expect(ctrl.isTestnet, isTrue);

    await EquinoxDeepLinkController.instance.handleUriString(
      'equinox://pay?to=eqx1mainnetvictim&amount=10&asset=EQX&network=mainnet',
    );

    expect(ctrl.isTestnet, isTrue);
    EquinoxDeepLinkController.instance.resetForTest();
  });
}
