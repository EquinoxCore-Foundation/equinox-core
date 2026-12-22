import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:http/http.dart' as http;

import '../eqx_multichain_vault.dart';
import 'eqx_ed25519.dart';
import 'network_controller.dart';

typedef JsonMap = Map<String, dynamic>;

class EquinoxUtxo {
  const EquinoxUtxo({
    required this.txidHex,
    required this.vout,
    required this.valueAtomic,
  });

  final String txidHex;
  final int vout;
  final BigInt valueAtomic;
}

class EquinoxFeeEstimate {
  const EquinoxFeeEstimate({
    required this.standardFeeAtomic,
    required this.fastFeeAtomic,
    required this.minRelayFeeAtomic,
  });

  final BigInt standardFeeAtomic;
  final BigInt fastFeeAtomic;
  final BigInt minRelayFeeAtomic;
}

class EquinoxSendResult {
  const EquinoxSendResult({
    required this.txid,
    required this.feeAtomic,
    required this.sentAtomic,
    required this.changeAtomic,
    required this.recipientAddress,
    required this.changeAddress,
    required this.status,
  });

  final String txid;
  final BigInt feeAtomic;
  final BigInt sentAtomic;
  final BigInt changeAtomic;
  final String recipientAddress;
  final String changeAddress;
  final String status;
}

class EquinoxBalanceSnapshot {
  const EquinoxBalanceSnapshot({
    this.balanceEqx,
    this.balanceAtomic,
    required this.unconfirmedIncomingAtomic,
    required this.unconfirmedOutgoingAtomic,
    this.blockHeight,
  });

  final String? balanceEqx;
  final BigInt? balanceAtomic;
  final BigInt unconfirmedIncomingAtomic;
  final BigInt unconfirmedOutgoingAtomic;
  final int? blockHeight;

  bool get hasUnconfirmedIncoming => unconfirmedIncomingAtomic > BigInt.zero;

  String get unconfirmedIncomingEqx =>
      EquinoxRpcService.formatAtomicToEqx(unconfirmedIncomingAtomic);
}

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
  static const String _txSighashDomain = 'EQX_TX_SIGHASH_V2';
  static const String _txSignDomain = 'EQX_MAINNET_9333_TX_V1';
  static const String _txIdDomain = 'EQX_TXID_V2';
  static const int txVersionV2 = 2;
  static const int atomicUnitsPerEqx = 100000000;
  static const int eqiPerEqx = atomicUnitsPerEqx;
  static final BigInt maxSupplyEqi =
      BigInt.from(21000000) * BigInt.from(eqiPerEqx);
  static final BigInt defaultMinFeeAtomic = BigInt.from(1000);

  static String atomicUnitSymbol({bool? isTestnet}) {
    final testnet = isTestnet ?? NetworkController.instance.isTestnet;
    return testnet ? 'teqi' : 'eqi';
  }

  static String formatAtomicToEqx(BigInt atomic) {
    final divisor = BigInt.from(atomicUnitsPerEqx);
    final whole = atomic ~/ divisor;
    final fraction = (atomic % divisor).toString().padLeft(8, '0');
    return '$whole.$fraction';
  }

  static String formatBigIntWithCommas(BigInt value) {
    final isNeg = value.isNegative;
    final digits = (isNeg ? -value : value).toString();
    final buf = StringBuffer();
    if (isNeg) buf.write('-');
    for (var i = 0; i < digits.length; i++) {
      if (i > 0 && (digits.length - i) % 3 == 0) {
        buf.write(',');
      }
      buf.write(digits[i]);
    }
    return buf.toString();
  }

  static String formatEqiWithUnit(BigInt eqi, {bool? isTestnet}) {
    return '${formatBigIntWithCommas(eqi)} ${atomicUnitSymbol(isTestnet: isTestnet)}';
  }

  /// Dual-unit formatter for fees and micro-transactions:
  /// e.g. `0.00001000 tEQX (1,000 teqi)` on Testnet or `0.00001000 EQX (1,000 eqi)` on Mainnet.
  static String formatDualEqxEqi(
    BigInt eqi, {
    bool? isTestnet,
    String? coinSymbol,
  }) {
    final testnet = isTestnet ?? NetworkController.instance.isTestnet;
    final ticker = coinSymbol ?? (testnet ? 'tEQX' : 'EQX');
    return '${formatAtomicToEqx(eqi)} $ticker (${formatEqiWithUnit(eqi, isTestnet: testnet)})';
  }

  /// Uses dual `EQX (eqi/teqi)` formatting for fees and small amounts (< 1 EQX),
  /// and standard 8-decimal `EQX/tEQX` formatting for larger amounts.
  static String formatSmallOrFeeAmount(
    BigInt eqi, {
    bool? isTestnet,
    String? coinSymbol,
  }) {
    final testnet = isTestnet ?? NetworkController.instance.isTestnet;
    final ticker = coinSymbol ?? (testnet ? 'tEQX' : 'EQX');
    if (eqi < BigInt.from(eqiPerEqx)) {
      return formatDualEqxEqi(eqi, isTestnet: testnet, coinSymbol: ticker);
    }
    return '${formatAtomicToEqx(eqi)} $ticker';
  }

  /// Parses a human-readable decimal EQX/tEQX amount (up to 8 decimals) into atomic units.
  static BigInt parseDecimalEqxToAtomic(String input) {
    final trimmed = input.trim();
    final match = RegExp(r'^(\d+)(?:\.(\d{1,8}))?$').firstMatch(trimmed);
    if (match == null) {
      throw const FormatException(
        'Enter a valid positive amount with up to 8 decimal places.',
      );
    }
    final whole = BigInt.parse(match.group(1)!);
    final fracStr = (match.group(2) ?? '').padRight(8, '0');
    final frac = BigInt.parse(fracStr);
    final total = whole * BigInt.from(atomicUnitsPerEqx) + frac;
    if (total <= BigInt.zero) {
      throw const FormatException('Amount must be greater than 0.');
    }
    return total;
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
    // Prefer spendable/confirmed atomic balance over total_atomic (which can include locked coins).
    for (final key in const <String>[
      'spendable_atomic',
      'balance_atomic',
      'total_atomic',
    ]) {
      final parsed = _tryParseBigInt(result[key]);
      if (parsed != null) {
        return formatAtomicToEqx(parsed);
      }
    }

    for (final key in const <String>['spendable_eqx', 'balance_eqx']) {
      final normalized = _tryNormalizeDecimalEqx(result[key]);
      if (normalized != null) {
        return normalized;
      }
    }
    return null;
  }

  static EquinoxBalanceSnapshot parseBalanceSnapshot(
    Map<String, dynamic> result,
  ) {
    BigInt? balanceAtomic;
    for (final key in const <String>[
      'spendable_atomic',
      'balance_atomic',
      'total_atomic',
    ]) {
      final parsed = _tryParseBigInt(result[key]);
      if (parsed != null) {
        balanceAtomic = parsed;
        break;
      }
    }
    final balanceEqx = parseBalanceEqx(result);
    if (balanceAtomic == null && balanceEqx != null) {
      try {
        balanceAtomic = parseDecimalEqxToAtomic(balanceEqx);
      } catch (_) {}
    }
    final unconfirmedIncomingAtomic =
        _tryParseBigInt(result['unconfirmed_incoming']) ?? BigInt.zero;
    final unconfirmedOutgoingAtomic =
        _tryParseBigInt(result['unconfirmed_outgoing']) ?? BigInt.zero;
    final rawHeight = result['block_height'] ?? result['tip_height'];
    int? blockHeight;
    if (rawHeight is int) {
      blockHeight = rawHeight;
    } else if (rawHeight is num) {
      blockHeight = rawHeight.toInt();
    } else if (rawHeight is String) {
      blockHeight = int.tryParse(rawHeight.trim());
    }
    return EquinoxBalanceSnapshot(
      balanceEqx: balanceEqx,
      balanceAtomic: balanceAtomic,
      unconfirmedIncomingAtomic: unconfirmedIncomingAtomic,
      unconfirmedOutgoingAtomic: unconfirmedOutgoingAtomic,
      blockHeight: blockHeight,
    );
  }

  static String _toHex(List<int> bytes) =>
      bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

  static Uint8List _u16ToLeBytes(int value) {
    return Uint8List.fromList([value & 0xff, (value >> 8) & 0xff]);
  }

  static Uint8List _u32ToLeBytes(int value) {
    return Uint8List.fromList([
      value & 0xff,
      (value >> 8) & 0xff,
      (value >> 16) & 0xff,
      (value >> 24) & 0xff,
    ]);
  }

  static Uint8List _u64ToLeBytes(int value) {
    var val = BigInt.from(value);
    final out = Uint8List(8);
    for (var i = 0; i < 8; i++) {
      out[i] = (val & BigInt.from(0xff)).toInt();
      val >>= 8;
    }
    return out;
  }

  static Uint8List _u128BigIntToLeBytes(BigInt val) {
    if (val < BigInt.zero) {
      throw ArgumentError.value(val, 'val', 'Must be non-negative');
    }
    var remaining = val;
    final out = Uint8List(16);
    for (var i = 0; i < 16; i++) {
      out[i] = (remaining & BigInt.from(0xff)).toInt();
      remaining >>= 8;
    }
    if (remaining != BigInt.zero) {
      throw ArgumentError.value(val, 'val', 'Exceeds u128');
    }
    return out;
  }

  static Uint8List _u128DecimalToLeBytes(String decimalValue) {
    return _u128BigIntToLeBytes(BigInt.parse(decimalValue.trim()));
  }

  static Uint8List _hexToBytes32(String hexStr) {
    final clean = hexStr.trim().replaceFirst(RegExp(r'^0[xX]'), '');
    if (clean.length != 64 || !RegExp(r'^[0-9a-fA-F]{64}$').hasMatch(clean)) {
      throw FormatException('Invalid 32-byte hex TXID: $hexStr');
    }
    final out = Uint8List(32);
    for (var i = 0; i < 32; i++) {
      out[i] = int.parse(clean.substring(i * 2, i * 2 + 2), radix: 16);
    }
    return out;
  }

  static Uint8List _domainHash(String domain, Uint8List payload) {
    final first = sha256.convert([
      ...utf8.encode(domain),
      ..._u64ToLeBytes(payload.length),
      ...payload,
    ]).bytes;
    return Uint8List.fromList(sha256.convert(first).bytes);
  }

  /// Estimates the encoded wire byte length of a v2 P2PKH transaction
  /// (`11 + 133 * inputs + 2 + 38 * outputs`).
  static int estimateP2pkhTxBytes({
    required int inputCount,
    required int outputCount,
  }) =>
      11 + (inputCount * 133) + 2 + (outputCount * 38);

  /// Builds and signs a v2 P2PKH transaction matching `crates/equinox_node/src/tx.rs`.
  static ({Uint8List rawBytes, String rawHex, String txid})
      buildAndSignP2pkhTransferV2({
    required Uint8List signingSeed32,
    required Uint8List publicKey,
    required int chainId,
    required List<EquinoxUtxo> inputs,
    required List<({Uint8List scriptHash160, BigInt valueAtomic})> outputs,
  }) {
    if (inputs.isEmpty || outputs.isEmpty) {
      throw ArgumentError('Transaction requires at least 1 input and 1 output.');
    }
    if (publicKey.length != 32) {
      throw ArgumentError.value(publicKey.length, 'publicKey', 'Must be 32 bytes');
    }

    final inputOutpoints = inputs
        .map((u) => (txid: _hexToBytes32(u.txidHex), vout: u.vout))
        .toList();

    final sighashBuf = BytesBuilder(copy: false)
      ..add(utf8.encode(_txSighashDomain))
      ..addByte(txVersionV2)
      ..add(_u64ToLeBytes(chainId))
      ..add(_u16ToLeBytes(inputOutpoints.length));
    for (final op in inputOutpoints) {
      sighashBuf
        ..add(op.txid)
        ..add(_u32ToLeBytes(op.vout));
    }
    sighashBuf.add(_u16ToLeBytes(outputs.length));
    for (final out in outputs) {
      if (out.valueAtomic <= BigInt.zero) {
        throw ArgumentError('Output value must be positive.');
      }
      if (out.scriptHash160.length != 20) {
        throw ArgumentError('Output scriptHash160 must be 20 bytes.');
      }
      sighashBuf
        ..add(_u128BigIntToLeBytes(out.valueAtomic))
        ..addByte(0x01)
        ..addByte(0x01)
        ..add(out.scriptHash160);
    }

    final sighash = Uint8List.fromList(
      sha256.convert(sighashBuf.takeBytes()).bytes,
    );
    final signDigest = _domainHash(_txSignDomain, sighash);
    final signature = EquinoxEd25519.sign(signingSeed32, signDigest);

    final txBuf = BytesBuilder(copy: false)
      ..addByte(txVersionV2)
      ..add(_u64ToLeBytes(chainId))
      ..add(_u16ToLeBytes(inputOutpoints.length));
    for (final op in inputOutpoints) {
      txBuf
        ..add(op.txid)
        ..add(_u32ToLeBytes(op.vout))
        ..addByte(0x01) // UnlockProof::P2PKH
        ..add(publicKey)
        ..add(signature);
    }
    txBuf.add(_u16ToLeBytes(outputs.length));
    for (final out in outputs) {
      txBuf
        ..add(_u128BigIntToLeBytes(out.valueAtomic))
        ..addByte(0x01) // OutputPayload::Lock
        ..addByte(0x01) // LockCondition::P2PKH
        ..add(out.scriptHash160);
    }

    final rawBytes = txBuf.takeBytes();
    final txidBytes = sha256.convert([
      ...utf8.encode(_txIdDomain),
      ...rawBytes,
    ]).bytes;
    return (
      rawBytes: rawBytes,
      rawHex: '0x${_toHex(rawBytes)}',
      txid: _toHex(txidBytes),
    );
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

  Future<JsonMap> callRpc(String method, Object params) => _call(method, params);

  static const int maxSocketRetries = 2;

  static bool _isTransientSocketError(Object error) {
    if (error is http.ClientException || error is TimeoutException) {
      return true;
    }
    final typeName = error.runtimeType.toString();
    if (typeName.contains('HandshakeException') ||
        typeName.contains('SocketException') ||
        typeName.contains('HttpException')) {
      return true;
    }
    final msg = error.toString();
    return msg.contains('HandshakeException') ||
        msg.contains('SocketException') ||
        msg.contains('Connection closed before full header');
  }

  Future<JsonMap> _call(String method, Object params) async {
    final headers = <String, String>{
      'Content-Type': 'application/json',
      'Connection': 'close',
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
    final uri = Uri.parse(rpcUrl);

    for (var attempt = 0; attempt <= maxSocketRetries; attempt++) {
      final client = _httpClient ?? http.Client();
      final ownsClient = _httpClient == null;
      try {
        final response = await client
            .post(uri, headers: headers, body: payload)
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
      } catch (error) {
        if (attempt < maxSocketRetries && _isTransientSocketError(error)) {
          continue;
        }
        rethrow;
      } finally {
        if (ownsClient) {
          client.close();
        }
      }
    }
    return <String, dynamic>{'error': 'Exhausted RPC retries'};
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

  Future<EquinoxBalanceSnapshot> getBalanceSnapshot(String address) async {
    final raw = await getBalance(address);
    return parseBalanceSnapshot(raw);
  }

  Future<EquinoxFeeEstimate> getFeeEstimate() async {
    final res = await _call('eqx_getFeeEstimate', const <dynamic>[]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final result = res['result'];
    if (result is Map) {
      final map = Map<String, dynamic>.from(result);
      final minRelay =
          _tryParseBigInt(map['min_relay_fee_atomic']) ?? defaultMinFeeAtomic;
      final standard =
          _tryParseBigInt(map['standard_fee_atomic']) ?? minRelay;
      final fast = _tryParseBigInt(map['fast_fee_atomic']) ?? standard;
      return EquinoxFeeEstimate(
        standardFeeAtomic: standard > BigInt.zero ? standard : defaultMinFeeAtomic,
        fastFeeAtomic: fast > BigInt.zero ? fast : defaultMinFeeAtomic,
        minRelayFeeAtomic: minRelay > BigInt.zero ? minRelay : defaultMinFeeAtomic,
      );
    }
    return EquinoxFeeEstimate(
      standardFeeAtomic: defaultMinFeeAtomic,
      fastFeeAtomic: defaultMinFeeAtomic * BigInt.from(2),
      minRelayFeeAtomic: defaultMinFeeAtomic,
    );
  }

  Future<List<EquinoxUtxo>> getUtxos(String address) async {
    final res = await _call('eqx_getUtxos', <dynamic>[address.trim()]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final rawResult = res['result'];
    final List<dynamic>? list = rawResult is List
        ? rawResult
        : rawResult is Map && rawResult['utxos'] is List
            ? rawResult['utxos'] as List
            : null;
    if (list == null) {
      return const <EquinoxUtxo>[];
    }
    final utxos = <EquinoxUtxo>[];
    final seenOutpoints = <String>{};
    for (final item in list) {
      if (item is! Map) continue;
      final txid = item['txid']?.toString().trim() ?? '';
      final voutRaw = item['vout'];
      final vout = voutRaw is int
          ? voutRaw
          : int.tryParse(voutRaw?.toString() ?? '');
      final value = _tryParseBigInt(
        item['value_atomic'] ?? item['amount_atomic'],
      );
      if (txid.isNotEmpty &&
          vout != null &&
          vout >= 0 &&
          value != null &&
          value > BigInt.zero &&
          seenOutpoints.add('${txid.toLowerCase()}:$vout')) {
        utxos.add(EquinoxUtxo(txidHex: txid, vout: vout, valueAtomic: value));
      }
    }
    return utxos;
  }

  Future<String> resolveNameAddress(String handle) async {
    final res = await _call('eqx_resolveName', <dynamic>[handle.trim()]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final result = res['result'];
    if (result is Map && result['found'] == true) {
      final owner = result['owner_address']?.toString().trim() ?? '';
      if (owner.isNotEmpty) {
        return owner;
      }
    }
    throw StateError('Unregistered @name.eqx handle: ${handle.trim()}');
  }

  Future<JsonMap> sendRawTransaction(String rawHex) async {
    final res = await _call('eqx_sendRawTransaction', <dynamic>[rawHex.trim()]);
    if (res['error'] != null) {
      final err = res['error'];
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final result = res['result'];
    if (result is Map) {
      return Map<String, dynamic>.from(result);
    }
    if (result is String && result.trim().isNotEmpty) {
      return <String, dynamic>{
        'status': 'accepted_in_mempool',
        'txid': result.trim(),
      };
    }
    throw StateError('Unexpected eqx_sendRawTransaction response');
  }

  /// Fetches UTXOs from `eqx_getUtxos`, selects inputs, builds and signs a
  /// v2 P2PKH raw transaction with change back to the sender, and broadcasts
  /// it via `eqx_sendRawTransaction`.
  Future<EquinoxSendResult> sendEquinoxTransfer({
    required String recipientAddressOrHandle,
    required BigInt amountAtomic,
    BigInt? feeAtomicOverride,
  }) async {
    if (amountAtomic <= BigInt.zero) {
      throw ArgumentError.value(
        amountAtomic,
        'amountAtomic',
        'Transfer amount must be positive.',
      );
    }
    final cfg = networkConfig;
    final mnemonic = await EqxMultiChainVault.requireUnlockedSeed();
    final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
      mnemonic,
      networkConfig: cfg,
    );
    try {
      final senderChangeH160 = EqxMultiChainVault.hash160(kp.publicKey);
      final standardAddr =
          EqxMultiChainVault.deriveStandardEqxAddress(kp.publicKey);

      final trimmedRecipient = recipientAddressOrHandle.trim();
      final resolvedRecipient =
          (trimmedRecipient.startsWith('@') || trimmedRecipient.endsWith('.eqx'))
              ? await resolveNameAddress(trimmedRecipient)
              : trimmedRecipient;
      final recipientH160 = EqxMultiChainVault.decodeEquinoxAddressHash160(
        resolvedRecipient,
        networkConfig: cfg,
      );

      var utxos = await getUtxos(kp.address);
      if (utxos.isEmpty && standardAddr != kp.address) {
        utxos = await getUtxos(standardAddr);
      }
      if (utxos.isEmpty) {
        throw StateError(
          'No spendable ${cfg.symbol} UTXOs available for ${kp.address}.',
        );
      }

      final feeEstimate = feeAtomicOverride != null
          ? EquinoxFeeEstimate(
              standardFeeAtomic: feeAtomicOverride,
              fastFeeAtomic: feeAtomicOverride,
              minRelayFeeAtomic: defaultMinFeeAtomic,
            )
          : await getFeeEstimate().catchError(
              (_) => EquinoxFeeEstimate(
                standardFeeAtomic: defaultMinFeeAtomic,
                fastFeeAtomic: defaultMinFeeAtomic * BigInt.from(2),
                minRelayFeeAtomic: defaultMinFeeAtomic,
              ),
            );

      // Sort deterministically (smallest-first) and select enough inputs for amount + fee.
      final orderedUtxos = List<EquinoxUtxo>.from(utxos)
        ..sort((a, b) => a.valueAtomic.compareTo(b.valueAtomic));

      final selected = <EquinoxUtxo>[];
      var totalIn = BigInt.zero;
      var effectiveFee = feeEstimate.standardFeeAtomic;

      for (final utxo in orderedUtxos) {
        selected.add(utxo);
        totalIn += utxo.valueAtomic;
        final estimatedWithChange = BigInt.from(
          estimateP2pkhTxBytes(inputCount: selected.length, outputCount: 2),
        );
        effectiveFee = feeEstimate.standardFeeAtomic > estimatedWithChange
            ? feeEstimate.standardFeeAtomic
            : estimatedWithChange;
        if (effectiveFee < feeEstimate.minRelayFeeAtomic) {
          effectiveFee = feeEstimate.minRelayFeeAtomic;
        }
        if (totalIn >= amountAtomic + effectiveFee) {
          break;
        }
      }

      if (totalIn < amountAtomic + effectiveFee) {
        throw StateError(
          'Insufficient ${cfg.symbol} balance: need '
          '${formatAtomicToEqx(amountAtomic + effectiveFee)} ${cfg.symbol} '
          '(including fee), available ${formatAtomicToEqx(totalIn)} ${cfg.symbol}.',
        );
      }

      var changeAtomic = totalIn - amountAtomic - effectiveFee;
      // Check exact 1-output fee if there is no change output.
      final outputs = <({Uint8List scriptHash160, BigInt valueAtomic})>[
        (scriptHash160: recipientH160, valueAtomic: amountAtomic),
        if (changeAtomic > BigInt.zero)
          (scriptHash160: senderChangeH160, valueAtomic: changeAtomic),
      ];

      final signed = buildAndSignP2pkhTransferV2(
        signingSeed32: kp.seed32,
        publicKey: kp.publicKey,
        chainId: cfg.chainId,
        inputs: selected,
        outputs: outputs,
      );
      final broadcast = await sendRawTransaction(signed.rawHex);
      final returnedTxid = broadcast['txid']?.toString().trim();
      final returnedFee = _tryParseBigInt(broadcast['fee_atomic']);

      return EquinoxSendResult(
        txid: (returnedTxid != null && returnedTxid.isNotEmpty)
            ? returnedTxid
            : signed.txid,
        feeAtomic: returnedFee ?? effectiveFee,
        sentAtomic: amountAtomic,
        changeAtomic: changeAtomic,
        recipientAddress: resolvedRecipient,
        changeAddress: kp.address,
        status: broadcast['status']?.toString() ?? 'accepted_in_mempool',
      );
    } finally {
      kp.seed32.fillRange(0, kp.seed32.length, 0);
    }
  }

  static const List<int> supportedSwapFeeTiersBps = <int>[3, 30, 90];

  static int _validateFeeTierBps(int feeTierBps) {
    if (!supportedSwapFeeTiersBps.contains(feeTierBps)) {
      throw ArgumentError.value(
        feeTierBps,
        'feeTierBps',
        'Supported fee tiers are 3 (0.03% Stable), 30 (0.30% Standard), and 90 (0.90% Volatile).',
      );
    }
    return feeTierBps;
  }

  Future<JsonMap> _callCheckedResult(String method, Object params) async {
    final res = await _call(method, params);
    final err = res['error'];
    if (err != null) {
      throw StateError(
        err is Map ? '${err['message'] ?? err}' : err.toString(),
      );
    }
    final result = res['result'];
    if (result is Map) {
      return Map<String, dynamic>.from(result);
    }
    throw StateError('Unexpected $method response');
  }

  /// Calls `eqx_getSwapQuote` passing [feeTierBps] (3, 30, or 90) and [hookId].
  Future<JsonMap> getSwapQuote({
    required String poolId,
    required String inputToken,
    required BigInt amountInAtomic,
    int feeTierBps = 30,
    String hookId = 'standard',
    BigInt? minOutputAtomic,
    String? trader,
  }) {
    final validatedTier = _validateFeeTierBps(feeTierBps);
    final cleanHook = hookId.trim().isEmpty ? 'standard' : hookId.trim();
    return _callCheckedResult('eqx_getSwapQuote', <String, dynamic>{
      'pool_id': poolId.trim(),
      'input_token': inputToken.trim().toUpperCase(),
      'amount_in_atomic': amountInAtomic.toString(),
      'fee_tier_bps': validatedTier,
      'hook_id': cleanHook,
      if (minOutputAtomic != null && minOutputAtomic > BigInt.zero)
        'min_output_atomic': minOutputAtomic.toString(),
      if (trader != null && trader.trim().isNotEmpty) 'trader': trader.trim(),
    });
  }

  /// Calls `eqx_executeSwap` passing [feeTierBps] (3, 30, or 90) and [hookId].
  Future<JsonMap> executeSwap({
    required String poolId,
    required String inputToken,
    required BigInt amountInAtomic,
    required BigInt minOutputAtomic,
    int feeTierBps = 30,
    String hookId = 'standard',
    String? trader,
  }) {
    final validatedTier = _validateFeeTierBps(feeTierBps);
    final cleanHook = hookId.trim().isEmpty ? 'standard' : hookId.trim();
    return _callCheckedResult('eqx_executeSwap', <String, dynamic>{
      'pool_id': poolId.trim(),
      'input_token': inputToken.trim().toUpperCase(),
      'amount_in_atomic': amountInAtomic.toString(),
      'min_output_atomic': minOutputAtomic.toString(),
      'fee_tier_bps': validatedTier,
      'hook_id': cleanHook,
      if (trader != null && trader.trim().isNotEmpty) 'trader': trader.trim(),
    });
  }

  /// Calls `eqx_addLiquidity` to supply tokens to an Equinox AMM pool.
  Future<JsonMap> addLiquidity({
    required String poolId,
    required String provider,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
    int? lockUntilHeight,
  }) {
    return _callCheckedResult('eqx_addLiquidity', <String, dynamic>{
      'pool_id': poolId.trim(),
      'provider': provider.trim(),
      'amount_a_atomic': amountAAtomic.toString(),
      'amount_b_atomic': amountBAtomic.toString(),
      if (lockUntilHeight != null && lockUntilHeight > 0)
        'lock_until_height': lockUntilHeight,
    });
  }

  /// Calls `eqx_removeLiquidity` to burn LP shares and withdraw pool reserves.
  Future<JsonMap> removeLiquidity({
    required String poolId,
    required String provider,
    required BigInt lpSharesAtomic,
  }) {
    return _callCheckedResult('eqx_removeLiquidity', <String, dynamic>{
      'pool_id': poolId.trim(),
      'provider': provider.trim(),
      'lp_shares_atomic': lpSharesAtomic.toString(),
    });
  }

  /// Calls `eqx_getLaunches` to fetch Testnet (Chain ID 9333) Fair Launchpad campaigns.
  Future<JsonMap> getLaunches({String? status}) {
    return _callCheckedResult('eqx_getLaunches', <String, dynamic>{
      if (status != null && status.trim().isNotEmpty) 'status': status.trim(),
    });
  }

  /// Calls `eqx_getLaunchInfo` for campaign details and optional contributor breakdown.
  Future<JsonMap> getLaunchInfo({
    required String launchId,
    String? contributor,
  }) {
    return _callCheckedResult('eqx_getLaunchInfo', <String, dynamic>{
      'launch_id': launchId.trim(),
      if (contributor != null && contributor.trim().isNotEmpty)
        'contributor': contributor.trim(),
    });
  }

  /// Calls `eqx_createLaunch` to deploy a Fair Auction or Instant Community launch on Testnet 9333.
  Future<JsonMap> createLaunch(Map<String, dynamic> params) {
    return _callCheckedResult('eqx_createLaunch', params);
  }

  /// Calls `eqx_contributeLaunch` to contribute tEQX/tUSDT to a live launch campaign.
  Future<JsonMap> contributeLaunch({
    required String launchId,
    required String contributor,
    required BigInt amountAtomic,
  }) {
    return _callCheckedResult('eqx_contributeLaunch', <String, dynamic>{
      'launch_id': launchId.trim(),
      'contributor': contributor.trim(),
      'amount_atomic': amountAtomic.toString(),
    });
  }

  /// Calls `eqx_finalizeLaunch` to finalize a succeeded campaign and seed its DEX pool.
  Future<JsonMap> finalizeLaunch({
    required String launchId,
    String? tier,
    bool? dynamicEnabled,
  }) {
    return _callCheckedResult('eqx_finalizeLaunch', <String, dynamic>{
      'launch_id': launchId.trim(),
      if (tier != null && tier.trim().isNotEmpty) 'tier': tier.trim(),
      if (dynamicEnabled != null) 'dynamic_enabled': dynamicEnabled,
    });
  }

  /// Calls `eqx_claimLaunchTokens` to claim allocated tokens after vesting unlocks.
  Future<JsonMap> claimLaunchTokens({
    required String launchId,
    required String contributor,
    int? currentTimestamp,
  }) {
    return _callCheckedResult('eqx_claimLaunchTokens', <String, dynamic>{
      'launch_id': launchId.trim(),
      'contributor': contributor.trim(),
      if (currentTimestamp != null) 'current_timestamp': currentTimestamp,
    });
  }

  /// Calls `eqx_refundLaunchpad` to refund contributions on a failed or cancelled launch.
  Future<JsonMap> refundLaunchpad({
    required String launchId,
    required String contributor,
  }) {
    return _callCheckedResult('eqx_refundLaunchpad', <String, dynamic>{
      'launch_id': launchId.trim(),
      'contributor': contributor.trim(),
    });
  }

  /// Calls `eqx_cancelFairLaunch` so the campaign creator can cancel an active/upcoming launch.
  Future<JsonMap> cancelFairLaunch({
    required String launchId,
    required String creator,
  }) {
    return _callCheckedResult('eqx_cancelFairLaunch', <String, dynamic>{
      'launch_id': launchId.trim(),
      'creator': creator.trim(),
    });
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
