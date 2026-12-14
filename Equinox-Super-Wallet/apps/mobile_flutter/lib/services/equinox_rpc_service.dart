import 'dart:convert';
import 'dart:typed_data';

import 'package:http/http.dart' as http;

import '../eqx_multichain_vault.dart';
import 'eqx_ed25519.dart';
import 'network_controller.dart';

typedef JsonMap = Map<String, dynamic>;

class EquinoxRpcService {
  EquinoxRpcService({
    EquinoxNetworkConfig? networkConfig,
    this.bearerToken,
    this.connectTimeout = NetworkController.defaultRpcConnectTimeout,
    this.requestTimeout = NetworkController.defaultRpcRequestTimeout,
    http.Client? httpClient,
  })  : _overrideConfig = networkConfig,
        _httpClient = httpClient;

  final EquinoxNetworkConfig? _overrideConfig;
  final String? bearerToken;
  final Duration connectTimeout;
  final Duration requestTimeout;
  final http.Client? _httpClient;

  EquinoxNetworkConfig get networkConfig =>
      _overrideConfig ?? NetworkController.instance.config;

  String get rpcUrl => networkConfig.rpcUrl;
  int get expectedChainId => networkConfig.chainId;
  String get addressPrefix => networkConfig.addressPrefix;

  static const String _tokenAuthDomain = 'EQUINOX_TOKEN_TX_V1:';
  static const int atomicUnitsPerEqx = 100000000;

  static String formatAtomicToEqx(BigInt atomic) {
    final divisor = BigInt.from(atomicUnitsPerEqx);
    final whole = atomic ~/ divisor;
    final fraction = (atomic % divisor).toString().padLeft(8, '0');
    return '$whole.$fraction';
  }

  static BigInt? _tryParseBigInt(dynamic raw) {
    if (raw == null) return null;
    if (raw is int) return raw >= 0 ? BigInt.from(raw) : null;
    if (raw is num) {
      if (!raw.isFinite || raw < 0) return null;
      return BigInt.from(raw.truncate());
    }
    if (raw is String) {
      final trimmed = raw.trim();
      if (trimmed.isEmpty) return null;
      final direct = BigInt.tryParse(trimmed);
      if (direct != null) return direct >= BigInt.zero ? direct : null;
      final asDouble = double.tryParse(trimmed);
      if (asDouble != null &&
          asDouble.isFinite &&
          asDouble >= 0 &&
          asDouble == asDouble.truncateToDouble()) {
        return BigInt.from(asDouble.truncate());
      }
    }
    return null;
  }

  static String? _tryNormalizeDecimalEqx(dynamic raw) {
    if (raw == null) return null;
    if (raw is num) {
      if (!raw.isFinite || raw < 0) return null;
      return raw.toStringAsFixed(8);
    }
    if (raw is String) {
      final trimmed = raw.trim();
      if (!RegExp(r'^\d+(?:\.\d+)?$').hasMatch(trimmed)) return null;
      final parsed = double.tryParse(trimmed);
      if (parsed == null || !parsed.isFinite || parsed < 0) return null;
      if (!trimmed.contains('.')) {
        return '$trimmed.00000000';
      }
      final parts = trimmed.split('.');
      if (parts[1].length < 8) {
        return '${parts[0]}.${parts[1].padRight(8, '0')}';
      }
      return trimmed;
    }
    return null;
  }

  /// Parses `eqx_getBalance` RPC result supporting both `String` and `num`
  /// values across `balance_atomic`, `spendable_atomic`, `total_atomic`,
  /// `balance_eqx`, and `spendable_eqx` (`1 EQX = 100,000,000 atomic`).
  static String? parseBalanceEqx(Map<String, dynamic> result) {
    BigInt? bestAtomic;
    for (final raw in [
      result['balance_atomic'],
      result['spendable_atomic'],
      result['total_atomic'],
    ]) {
      final parsed = _tryParseBigInt(raw);
      if (parsed != null && (bestAtomic == null || parsed > bestAtomic)) {
        bestAtomic = parsed;
      }
    }

    String? bestFormatted;
    double bestFormattedVal = -1;
    for (final raw in [
      result['balance_eqx'],
      result['spendable_eqx'],
    ]) {
      final normalized = _tryNormalizeDecimalEqx(raw);
      if (normalized != null) {
        final val = double.tryParse(normalized) ?? 0;
        if (bestFormatted == null || val > bestFormattedVal) {
          bestFormatted = normalized;
          bestFormattedVal = val;
        }
      }
    }

    if (bestAtomic != null && bestAtomic > BigInt.zero) {
      return formatAtomicToEqx(bestAtomic);
    }
    if (bestFormatted != null && bestFormattedVal > 0) {
      return bestFormatted;
    }
    if (bestAtomic != null) {
      return formatAtomicToEqx(bestAtomic);
    }
    return bestFormatted;
  }

  static String _toHex(List<int> bytes) =>
      bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

  static Uint8List _u64ToLeBytes(int value) {
    final bd = ByteData(8);
    bd.setUint64(0, value, Endian.little);
    return bd.buffer.asUint8List();
  }

  static Uint8List _u128DecimalToLeBytes(String decimalValue) {
    var val = BigInt.parse(decimalValue.trim());
    if (val < BigInt.zero) {
      throw ArgumentError.value(decimalValue, 'decimalValue', 'Must be non-negative');
    }
    final out = Uint8List(16);
    for (var i = 0; i < 16; i++) {
      out[i] = (val & BigInt.from(0xff)).toInt();
      val >>= 8;
    }
    if (val != BigInt.zero) {
      throw ArgumentError.value(decimalValue, 'decimalValue', 'Exceeds u128');
    }
    return out;
  }

  /// Canonical message layout matching `equinox-core/src/token_auth.rs::build_deploy_message_with_expiry`.
  static Uint8List buildCanonicalDeployMessage({
    required String creator,
    required String name,
    required String ticker,
    required int decimals,
    required String totalSupply,
    required int nonce,
    required int expiryUnix,
  }) {
    final buf = BytesBuilder(copy: false)
      ..add(utf8.encode(_tokenAuthDomain))
      ..add(utf8.encode('DEPLOY:'))
      ..add(utf8.encode(creator.trim()))
      ..addByte(0x3a)
      ..add(utf8.encode(name.trim()))
      ..addByte(0x3a)
      ..add(utf8.encode(ticker.trim().toUpperCase()))
      ..addByte(0x3a)
      ..addByte(decimals & 0xff)
      ..add(_u128DecimalToLeBytes(totalSupply))
      ..add(_u64ToLeBytes(nonce))
      ..add(_u64ToLeBytes(expiryUnix));
    return buf.takeBytes();
  }

  /// Canonical message layout matching `equinox-core/src/token_auth.rs::build_transfer_message_with_expiry`.
  static Uint8List buildCanonicalTransferMessage({
    required String assetId,
    required String from,
    required String to,
    required String amount,
    required int nonce,
    required int expiryUnix,
  }) {
    final buf = BytesBuilder(copy: false)
      ..add(utf8.encode(_tokenAuthDomain))
      ..add(utf8.encode('TRANSFER:'))
      ..add(utf8.encode(assetId.trim()))
      ..addByte(0x3a)
      ..add(utf8.encode(from.trim()))
      ..addByte(0x3a)
      ..add(utf8.encode(to.trim()))
      ..addByte(0x3a)
      ..add(_u128DecimalToLeBytes(amount))
      ..add(_u64ToLeBytes(nonce))
      ..add(_u64ToLeBytes(expiryUnix));
    return buf.takeBytes();
  }

  /// Builds signed `eqx_deployToken` parameters matching `src/token_rpc.rs`.
  static JsonMap buildSignedDeployTokenParams({
    required String creator,
    required String name,
    required String ticker,
    required int decimals,
    required String totalSupply,
    required int nonce,
    required int expiryUnix,
    required Uint8List signingSeed32,
    required EquinoxNetworkConfig networkConfig,
  }) {
    final prefixErr = networkConfig.validateRecipientAddressError(creator);
    if (prefixErr != null) {
      throw FormatException(prefixErr);
    }
    final pubkey = EquinoxEd25519.publicKeyFromSeed(signingSeed32);
    final msg = buildCanonicalDeployMessage(
      creator: creator,
      name: name,
      ticker: ticker,
      decimals: decimals,
      totalSupply: totalSupply,
      nonce: nonce,
      expiryUnix: expiryUnix,
    );
    final sig = EquinoxEd25519.sign(signingSeed32, msg);
    return <String, dynamic>{
      'creator': creator.trim(),
      'name': name.trim(),
      'ticker': ticker.trim(),
      'decimals': decimals,
      'total_supply': totalSupply.trim(),
      'nonce': nonce,
      'expiry': expiryUnix,
      'chain_id': networkConfig.chainId,
      'address_prefix': networkConfig.addressPrefix,
      'public_key': _toHex(pubkey),
      'signature': _toHex(sig),
    };
  }

  /// Builds signed `eqx_transferToken` parameters matching `src/token_rpc.rs`.
  static JsonMap buildSignedTransferTokenParams({
    required String assetId,
    required String from,
    required String to,
    required String amount,
    required int nonce,
    required int expiryUnix,
    required Uint8List signingSeed32,
    required EquinoxNetworkConfig networkConfig,
  }) {
    final fromErr = networkConfig.validateRecipientAddressError(from);
    if (fromErr != null) {
      throw FormatException(fromErr);
    }
    final toErr = networkConfig.validateRecipientAddressError(to);
    if (toErr != null) {
      throw FormatException(toErr);
    }
    final pubkey = EquinoxEd25519.publicKeyFromSeed(signingSeed32);
    final msg = buildCanonicalTransferMessage(
      assetId: assetId,
      from: from,
      to: to,
      amount: amount,
      nonce: nonce,
      expiryUnix: expiryUnix,
    );
    final sig = EquinoxEd25519.sign(signingSeed32, msg);
    return <String, dynamic>{
      'asset_id': assetId.trim(),
      'from': from.trim(),
      'to': to.trim(),
      'amount': amount.trim(),
      'nonce': nonce,
      'expiry': expiryUnix,
      'chain_id': networkConfig.chainId,
      'address_prefix': networkConfig.addressPrefix,
      'public_key': _toHex(pubkey),
      'signature': _toHex(sig),
    };
  }

  Future<JsonMap> _call(String method, Object params) async {
    final client = _httpClient ?? http.Client();
    final ownsClient = _httpClient == null;
    try {
      final headers = <String, String>{
        'Content-Type': 'application/json',
      };
      final token = bearerToken?.trim() ?? '';
      if (token.isNotEmpty) {
        headers['Authorization'] = 'Bearer $token';
      }
      final payload = jsonEncode({
        'jsonrpc': '2.0',
        'id': DateTime.now().millisecondsSinceEpoch,
        'method': method,
        'params': params,
      });
      final response = await client
          .post(Uri.parse(rpcUrl), headers: headers, body: payload)
          .timeout(requestTimeout);
      final body = response.body;
      if (response.statusCode < 200 || response.statusCode >= 300) {
        try {
          final decodedErr = jsonDecode(body);
          if (decodedErr is Map && decodedErr['error'] != null) {
            return Map<String, dynamic>.from(decodedErr);
          }
        } catch (_) {}
        return <String, dynamic>{
          'error': <String, dynamic>{
            'code': response.statusCode,
            'message': 'HTTP ${response.statusCode}',
          },
        };
      }
      final decoded = jsonDecode(body);
      if (decoded is Map) {
        return Map<String, dynamic>.from(decoded);
      }
      return <String, dynamic>{'error': 'Invalid JSON-RPC response'};
    } finally {
      if (ownsClient) {
        client.close();
      }
    }
  }

  static JsonMap normalizeNodeStatus(Map<String, dynamic> raw) {
    return <String, dynamic>{
      ...raw,
      'tip_height': raw['tip_height'] ?? raw['best_height'] ?? 0,
      'best_height': raw['best_height'] ?? raw['tip_height'] ?? 0,
      'connected_peers': raw['connected_peers'] ?? raw['active_peers'] ?? 0,
      'active_peers': raw['active_peers'] ?? raw['connected_peers'] ?? 0,
      'pending_txns': raw['pending_txns'] ?? raw['mempool_tx_count'] ?? 0,
      'mempool_tx_count': raw['mempool_tx_count'] ?? raw['pending_txns'] ?? 0,
      'finalized_height': raw['finalized_height'] ?? 0,
      'utxo_count': raw['utxo_count'] ?? 0,
    };
  }

  Future<JsonMap> getNodeStatus() async {
    for (final method in const <String>[
      'eqx_getMetrics',
      'eqx_getChainInfo',
      'eqx_getNodeStatus',
    ]) {
      final res = await _call(method, const <dynamic>[]);
      if (res['error'] == null && res['result'] is Map) {
        final result = Map<String, dynamic>.from(res['result'] as Map);
        return normalizeNodeStatus(result);
      }
    }
    throw StateError('Unable to query Equinox node status.');
  }

  Future<bool> isNodeOnline() async {
    try {
      for (final method in const <String>[
        'eqx_getMetrics',
        'eqx_getChainInfo',
        'eqx_getNodeStatus',
      ]) {
        final res = await _call(method, const <dynamic>[]);
        if (res['error'] == null && res['result'] is Map) {
          final result = Map<String, dynamic>.from(res['result'] as Map);
          final height = result['tip_height'] ?? result['best_height'];
          if (height != null) {
            return true;
          }
        }
      }
      return false;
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
    int? nonce,
    int? expiryUnix,
    Uint8List? signingSeed32,
  }) async {
    final cfg = networkConfig;
    final prefixErr = cfg.validateRecipientAddressError(creator);
    if (prefixErr != null) {
      return <String, dynamic>{'ok': false, 'error': prefixErr};
    }

    final Uint8List seedBytes;
    if (signingSeed32 != null) {
      seedBytes = signingSeed32;
    } else {
      final mnemonic = await EqxMultiChainVault.requireUnlockedSeed();
      final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
        mnemonic,
        networkConfig: cfg,
      );
      final standardAddr =
          EqxMultiChainVault.deriveStandardEqxAddress(kp.publicKey);
      if (kp.address != creator.trim() && standardAddr != creator.trim()) {
        return <String, dynamic>{
          'ok': false,
          'error': 'Creator address does not match unlocked wallet key',
        };
      }
      seedBytes = kp.seed32;
    }

    final effectiveNonce =
        nonce ?? DateTime.now().millisecondsSinceEpoch;
    final effectiveExpiry = expiryUnix ??
        (DateTime.now().millisecondsSinceEpoch ~/ 1000) + 300;
    final params = buildSignedDeployTokenParams(
      creator: creator,
      name: name,
      ticker: ticker,
      decimals: decimals,
      totalSupply: totalSupply,
      nonce: effectiveNonce,
      expiryUnix: effectiveExpiry,
      signingSeed32: seedBytes,
      networkConfig: cfg,
    );

    final res = await _call('eqx_deployToken', params);
    if (res['error'] != null) {
      final err = res['error'];
      return <String, dynamic>{
        'ok': false,
        'error': err is Map ? '${err['message'] ?? err}' : err.toString(),
      };
    }
    final data = res['result'] ?? res;
    if (data is Map) {
      return Map<String, dynamic>.from(data);
    }
    return <String, dynamic>{'ok': false, 'error': 'Unexpected RPC response'};
  }

  Future<JsonMap> transferToken({
    required String assetId,
    required String from,
    required String to,
    required String amount,
    int? nonce,
    int? expiryUnix,
    Uint8List? signingSeed32,
  }) async {
    final cfg = networkConfig;
    final fromErr = cfg.validateRecipientAddressError(from);
    if (fromErr != null) {
      return <String, dynamic>{'ok': false, 'error': fromErr};
    }
    final toErr = cfg.validateRecipientAddressError(to);
    if (toErr != null) {
      return <String, dynamic>{'ok': false, 'error': toErr};
    }

    final Uint8List seedBytes;
    if (signingSeed32 != null) {
      seedBytes = signingSeed32;
    } else {
      final mnemonic = await EqxMultiChainVault.requireUnlockedSeed();
      final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
        mnemonic,
        networkConfig: cfg,
      );
      final standardAddr =
          EqxMultiChainVault.deriveStandardEqxAddress(kp.publicKey);
      if (kp.address != from.trim() && standardAddr != from.trim()) {
        return <String, dynamic>{
          'ok': false,
          'error': 'Sender address does not match unlocked wallet key',
        };
      }
      seedBytes = kp.seed32;
    }

    final effectiveNonce =
        nonce ?? DateTime.now().millisecondsSinceEpoch;
    final effectiveExpiry = expiryUnix ??
        (DateTime.now().millisecondsSinceEpoch ~/ 1000) + 300;
    final params = buildSignedTransferTokenParams(
      assetId: assetId,
      from: from,
      to: to,
      amount: amount,
      nonce: effectiveNonce,
      expiryUnix: effectiveExpiry,
      signingSeed32: seedBytes,
      networkConfig: cfg,
    );

    final res = await _call('eqx_transferToken', params);
    if (res['error'] != null) {
      final err = res['error'];
      return <String, dynamic>{
        'ok': false,
        'error': err is Map ? '${err['message'] ?? err}' : err.toString(),
      };
    }
    final data = res['result'] ?? res;
    if (data is Map) {
      return Map<String, dynamic>.from(data);
    }
    return <String, dynamic>{'ok': false, 'error': 'Unexpected RPC response'};
  }

  Future<JsonMap> getBalance(String address) async {
    final res = await _call('eqx_getBalance', <dynamic>[address.trim()]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final data = res['result'];
    if (data is Map) {
      final map = Map<String, dynamic>.from(data);
      final parsedEqx = parseBalanceEqx(map);
      if (parsedEqx != null) {
        map['balance_eqx'] = parsedEqx;
      }
      return map;
    }
    throw StateError('Invalid eqx_getBalance response');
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
