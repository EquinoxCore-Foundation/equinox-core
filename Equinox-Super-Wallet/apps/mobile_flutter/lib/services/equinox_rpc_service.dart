import 'dart:convert';
import 'dart:io';

import 'network_controller.dart';

typedef JsonMap = Map<String, dynamic>;

class EquinoxRpcService {
  EquinoxRpcService({EquinoxNetworkConfig? networkConfig})
      : _overrideConfig = networkConfig;

  final EquinoxNetworkConfig? _overrideConfig;

  EquinoxNetworkConfig get networkConfig =>
      _overrideConfig ?? NetworkController.instance.config;

  String get rpcUrl => networkConfig.rpcUrl;
  int get expectedChainId => networkConfig.chainId;
  String get addressPrefix => networkConfig.addressPrefix;

  Future<JsonMap> _call(String method, Object params) async {
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 4);
    try {
      final request = await client.postUrl(Uri.parse(rpcUrl));
      request.headers.set(HttpHeaders.contentTypeHeader, 'application/json');
      final payload = jsonEncode({
        'jsonrpc': '2.0',
        'id': DateTime.now().millisecondsSinceEpoch,
        'method': method,
        'params': params,
      });
      request.write(payload);
      final response = await request.close();
      final body = await response.transform(utf8.decoder).join();
      final decoded = jsonDecode(body);
      if (decoded is Map) {
        return Map<String, dynamic>.from(decoded);
      }
      return <String, dynamic>{'error': 'Invalid JSON-RPC response'};
    } finally {
      client.close(force: true);
    }
  }

  Future<bool> isNodeOnline() async {
    try {
      final res = await _call('eqx_listTokens', <String, dynamic>{});
      return res['ok'] == true || res['result'] != null;
    } catch (_) {
      return false;
    }
  }

  Future<List<JsonMap>> listTokens() async {
    final res = await _call('eqx_listTokens', <String, dynamic>{});
    final data = res['result'] ?? res;
    if (data is Map && data['tokens'] is List) {
      final rawList = data['tokens'] as List;
      return rawList
          .whereType()
          .map((e) => Map<String, dynamic>.from(e))
          .toList();
    }
    return <JsonMap>[];
  }

  Future<JsonMap> deployToken({
    required String creator,
    required String name,
    required String ticker,
    required int decimals,
    required String totalSupply,
    int nonce = 1,
  }) async {
    final cfg = networkConfig;
    final prefixErr = cfg.validateRecipientAddressError(creator);
    if (prefixErr != null) {
      return <String, dynamic>{'ok': false, 'error': prefixErr};
    }
    final res = await _call('eqx_deployToken', <String, dynamic>{
      'creator': creator,
      'name': name,
      'ticker': ticker,
      'decimals': decimals,
      'total_supply': totalSupply,
      'nonce': nonce,
      'chain_id': cfg.chainId,
      'address_prefix': cfg.addressPrefix,
    });
    final data = res['result'] ?? res;
    if (data is Map) {
      return Map<String, dynamic>.from(data);
    }
    return <String, dynamic>{'ok': false, 'error': 'Unexpected RPC response'};
  }

  Future<JsonMap> requestTestnetFaucet({required String recipientAddress}) async {
    final cfg = networkConfig;
    if (!cfg.faucetEnabled) {
      throw StateError(
        'Faucet is strictly disabled on ${cfg.name} (faucetEnabled == false).',
      );
    }
    final prefixErr = cfg.validateRecipientAddressError(recipientAddress);
    if (prefixErr != null) {
      throw FormatException(prefixErr);
    }
    final res = await _call('eqx_faucet', <dynamic>[recipientAddress]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final data = res['result'] ?? res;
    if (data is Map) {
      return Map<String, dynamic>.from(data);
    }
    return <String, dynamic>{'ok': false, 'error': 'Unexpected faucet response'};
  }
}
