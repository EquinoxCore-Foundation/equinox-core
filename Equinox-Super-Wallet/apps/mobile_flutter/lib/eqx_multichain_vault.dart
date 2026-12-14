import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';
import 'package:bip32/bip32.dart' as bip32;
import 'package:bip39/bip39.dart' as bip39;
import 'package:crypto/crypto.dart';
import 'package:ed25519_hd_key/ed25519_hd_key.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:http/http.dart' as http;
import 'package:pointycastle/export.dart';
import 'package:web3dart/web3dart.dart';
import 'services/biometric_service.dart';
import 'services/equinox_rpc_service.dart';
import 'services/network_controller.dart';

class MultiChainAddresses {
  final String evmAddress;
  final String solanaAddress;
  final String eqxAddress;
  final String standardEqxAddress;
  final String bitcoinAddress;
  final int chainId;
  final String addressPrefix;

  const MultiChainAddresses({
    required this.evmAddress,
    required this.solanaAddress,
    required this.eqxAddress,
    this.standardEqxAddress = '',
    required this.bitcoinAddress,
    this.chainId = 9333,
    this.addressPrefix = 'teqx',
  });
}

class ChainBalance {
  final String chainName;
  final String symbol;
  final String address;
  final String balance;
  final String status;

  const ChainBalance({
    required this.chainName,
    required this.symbol,
    required this.address,
    required this.balance,
    required this.status,
  });

  String get assetId => '$chainName:$symbol';
}

class WalletUnlockException implements Exception {
  const WalletUnlockException();

  @override
  String toString() => 'Incorrect password';
}

class EqxMultiChainVault {
  static const _storageKeyVault = 'eqx_sovereign_encrypted_vault_v1';
  static const _storageKeyLegacySeed = 'eqx_sovereign_bip39_seed_v1';
  static const _storageKeyVisibleAssets = 'eqx_visible_crypto_assets_v1';
  static const _storage = FlutterSecureStorage(
    aOptions: AndroidOptions(encryptedSharedPreferences: true),
  );
  static const _vaultIterations = 210000;
  static const _vaultAad = 'equinox-wallet-vault-v1';
  static String? _unlockedMnemonic;
  static const _bitcoinApiBase = 'https://blockstream.info/api';
  static const tronMainnetRpcUrl = 'https://api.trongrid.io';
  static const _evmMainnetRpcs = <String, String>{
    'Ethereum': 'https://ethereum-rpc.publicnode.com',
    'BNB Smart Chain': 'https://bsc-rpc.publicnode.com',
    'Polygon': 'https://polygon-bor-rpc.publicnode.com',
    'Base': 'https://mainnet.base.org',
    'Arbitrum One': 'https://arb1.arbitrum.io/rpc',
    'Optimism': 'https://mainnet.optimism.io',
    'Avalanche C-Chain': 'https://api.avax.network/ext/bc/C/rpc',
  };
  static const _bscUsdtContract = '0x55d398326f99059fF775485246999027B3197955';
  static const _polygonUsdtContract =
      '0xc2132d05d31c914a87c6611c10748aeb04b58e8f';

  static String generateNewMnemonic() => bip39.generateMnemonic(strength: 128);

  static String normalizeMnemonic(String phrase) =>
      phrase.trim().toLowerCase().split(RegExp(r'\s+')).join(' ');

  static bool isValidMnemonic(String phrase) {
    final normalized = normalizeMnemonic(phrase);
    return normalized.split(' ').length == 12 &&
        bip39.validateMnemonic(normalized);
  }

  static bool get isUnlocked => _unlockedMnemonic != null;

  static Future<bool> hasEncryptedVault() async =>
      await _storage.read(key: _storageKeyVault) != null;

  static Map<String, String> encryptMnemonic(
    String mnemonic,
    String password,
  ) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException(
        'Invalid 12-word BIP-39 recovery phrase',
      );
    }
    _validatePassword(password);

    final random = Random.secure();
    final salt = _secureRandomBytes(random, 16);
    final nonce = _secureRandomBytes(random, 12);
    final key = _deriveVaultKey(password, salt, _vaultIterations);
    final cipher = GCMBlockCipher(AESEngine())
      ..init(
        true,
        AEADParameters(
          KeyParameter(key),
          128,
          nonce,
          Uint8List.fromList(utf8.encode(_vaultAad)),
        ),
      );
    final encrypted =
        cipher.process(Uint8List.fromList(utf8.encode(normalized)));
    final ciphertextLength = encrypted.length - 16;
    return {
      'version': '1',
      'iterations': '$_vaultIterations',
      'salt': base64Encode(salt),
      'nonce': base64Encode(nonce),
      'ciphertext': base64Encode(encrypted.sublist(0, ciphertextLength)),
      'tag': base64Encode(encrypted.sublist(ciphertextLength)),
    };
  }

  static String decryptMnemonic(
    Map<String, dynamic> vault,
    String password,
  ) {
    _validatePassword(password);
    try {
      if (vault['version'] != '1') {
        throw const FormatException('Unsupported encrypted wallet vault.');
      }
      final iterations = int.parse(vault['iterations'] as String);
      if (iterations < 100000 || iterations > 1000000) {
        throw const FormatException('Invalid encrypted wallet vault.');
      }
      final salt = base64Decode(vault['salt'] as String);
      final nonce = base64Decode(vault['nonce'] as String);
      final ciphertext = base64Decode(vault['ciphertext'] as String);
      final tag = base64Decode(vault['tag'] as String);
      if (salt.length != 16 || nonce.length != 12 || tag.length != 16) {
        throw const FormatException('Invalid encrypted wallet vault.');
      }
      final encrypted = Uint8List.fromList([...ciphertext, ...tag]);
      final cipher = GCMBlockCipher(AESEngine())
        ..init(
          false,
          AEADParameters(
            KeyParameter(_deriveVaultKey(password, salt, iterations)),
            128,
            nonce,
            Uint8List.fromList(utf8.encode(_vaultAad)),
          ),
        );
      final mnemonic = utf8.decode(cipher.process(encrypted));
      if (!isValidMnemonic(mnemonic)) {
        throw const WalletUnlockException();
      }
      return normalizeMnemonic(mnemonic);
    } on InvalidCipherTextException {
      throw const WalletUnlockException();
    } on WalletUnlockException {
      rethrow;
    } on FormatException {
      rethrow;
    } on Object {
      throw const FormatException('Invalid encrypted wallet vault.');
    }
  }

  static Future<void> createVault({
    required String mnemonic,
    required String password,
    bool replaceExisting = false,
  }) async {
    if (!replaceExisting && await hasEncryptedVault()) {
      throw StateError('A wallet vault already exists on this device.');
    }
    final encrypted = encryptMnemonic(mnemonic, password);
    await _storage.write(
      key: _storageKeyVault,
      value: jsonEncode(encrypted),
    );
    await _storage.delete(key: _storageKeyLegacySeed);
    _unlockedMnemonic = normalizeMnemonic(mnemonic);
  }

  static Future<String> unlockVault(String password) async {
    final serialized = await _storage.read(key: _storageKeyVault);
    if (serialized == null) {
      throw StateError('No encrypted wallet vault exists on this device.');
    }
    final decoded = jsonDecode(serialized);
    if (decoded is! Map<String, dynamic>) {
      throw const FormatException('Invalid encrypted wallet vault.');
    }
    final mnemonic = decryptMnemonic(decoded, password);
    await _storage.delete(key: _storageKeyLegacySeed);
    _unlockedMnemonic = mnemonic;
    return mnemonic;
  }

  static void lockVault() {
    _unlockedMnemonic = null;
  }

  static Future<String?> loadUnlockedSeed() async => _unlockedMnemonic;

  static Future<String> requireUnlockedSeed() async {
    final mnemonic = _unlockedMnemonic;
    if (mnemonic == null) {
      throw StateError('Unlock the wallet with its password first.');
    }
    return mnemonic;
  }

  static Uint8List _secureRandomBytes(Random random, int length) =>
      Uint8List.fromList(
          List<int>.generate(length, (_) => random.nextInt(256)));

  static Uint8List _deriveVaultKey(
    String password,
    Uint8List salt,
    int iterations,
  ) {
    final derivator = PBKDF2KeyDerivator(HMac(SHA256Digest(), 64))
      ..init(Pbkdf2Parameters(salt, iterations, 32));
    return derivator.process(Uint8List.fromList(utf8.encode(password)));
  }

  static void _validatePassword(String password) {
    if (password.length < 8) {
      throw ArgumentError.value(
        password.length,
        'password',
        'Password must be at least 8 characters.',
      );
    }
  }

  static Future<String> signEvmPersonalMessage({
    required String messageHex,
    required String address,
  }) async {
    if (!RegExp(r'^0x(?:[0-9a-fA-F]{2}){0,4096}$').hasMatch(messageHex)) {
      throw const FormatException(
        'Personal-sign messages must be even-length hex data up to 4 KB.',
      );
    }
    if (!RegExp(r'^0x[0-9a-fA-F]{40}$').hasMatch(address)) {
      throw const FormatException('The requested signing account is invalid.');
    }
    if (!await BiometricService.authenticateIfEnabled(
      reason: 'Authenticate to approve this message signature.',
    )) {
      throw StateError('Message signing was not authorized.');
    }

    final seed = await requireUnlockedSeed();
    if (!isValidMnemonic(seed)) {
      throw StateError('The wallet recovery phrase is invalid.');
    }
    final addresses = await deriveAddresses(seed);
    if (addresses.evmAddress.toLowerCase() != address.toLowerCase()) {
      throw StateError('The dApp requested a different wallet account.');
    }
    final child = bip32.BIP32
        .fromSeed(bip39.mnemonicToSeed(seed))
        .derivePath("m/44'/60'/0'/0/0");
    final privateKey = EthPrivateKey(child.privateKey!);
    final message = Uint8List.fromList([
      for (var index = 2; index < messageHex.length; index += 2)
        int.parse(messageHex.substring(index, index + 2), radix: 16),
    ]);
    final signature = privateKey.signPersonalMessageToUint8List(message);
    return '0x${signature.map((byte) => byte.toRadixString(16).padLeft(2, '0')).join()}';
  }

  static Future<Set<String>?> loadVisibleAssetIds() async {
    final value = await _storage.read(key: _storageKeyVisibleAssets);
    if (value == null) return null;
    final decoded = jsonDecode(value);
    if (decoded is! List || decoded.any((item) => item is! String)) {
      throw const FormatException(
          'Stored crypto asset preferences are invalid.');
    }
    return decoded.cast<String>().toSet();
  }

  static Future<void> saveVisibleAssetIds(Set<String> assetIds) async {
    final sortedIds = assetIds.toList()..sort();
    await _storage.write(
      key: _storageKeyVisibleAssets,
      value: jsonEncode(sortedIds),
    );
  }

  static Future<MultiChainAddresses> deriveAddresses(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) async {
    if (!isValidMnemonic(mnemonic)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final seed = bip39.mnemonicToSeed(normalizeMnemonic(mnemonic));

    // EVM (Ethereum and EVM-compatible networks) -> m/44'/60'/0'/0/0
    final rootEvm = bip32.BIP32.fromSeed(seed);
    final evmChild = rootEvm.derivePath("m/44'/60'/0'/0/0");
    final evmPriv = EthPrivateKey(evmChild.privateKey!);
    final evmAddr = evmPriv.address.hexEip55;

    // Bitcoin native SegWit (BIP-84) -> m/84'/0'/0'/0/0
    final btcChild = bip32.BIP32.fromSeed(seed).derivePath("m/84'/0'/0'/0/0");
    final btcPublicKey = btcChild.publicKey;
    final btcPubKeyHash = RIPEMD160Digest().process(
      Uint8List.fromList(sha256.convert(btcPublicKey).bytes),
    );
    final btcAddr = _encodeSegwitAddress('bc', 0, btcPubKeyHash);

    // Solana (SOL) -> m/44'/501'/0'/0'
    final solKey = await ED25519_HD_KEY.derivePath("m/44'/501'/0'/0'", seed);
    final solPub = await ED25519_HD_KEY.getPublicKey(solKey.key, false);
    final solAddr = _base58Encode(Uint8List.fromList(solPub));

    // 3. Equinox (EQX) -> m/44'/9333'/0'/0' (network-isolated prefix + Base58Check Hash160)
    final eqxKey = await ED25519_HD_KEY.derivePath("m/44'/9333'/0'/0'", seed);
    final eqxPub = await ED25519_HD_KEY.getPublicKey(eqxKey.key, false);
    final eqxHash = RIPEMD160Digest().process(
      Uint8List.fromList(sha256.convert(eqxPub).bytes),
    );
    final eqxAddr = _encodeNetworkPrefixedAddress(
      prefix: netConfig.addressPrefix,
      versionByte: netConfig.addressVersionByte,
      hash20: eqxHash,
    );
    final standardEqxAddr = _encodeNetworkPrefixedAddress(
      prefix: '',
      versionByte: 0x21,
      hash20: eqxHash,
    );

    return MultiChainAddresses(
      evmAddress: evmAddr,
      solanaAddress: solAddr,
      eqxAddress: eqxAddr,
      standardEqxAddress: standardEqxAddr,
      bitcoinAddress: btcAddr,
      chainId: netConfig.chainId,
      addressPrefix: netConfig.addressPrefix,
    );
  }

  static String _encodeNetworkPrefixedAddress({
    required String prefix,
    required int versionByte,
    required List<int> hash20,
  }) {
    final payload = Uint8List.fromList([versionByte, ...hash20]);
    final first = sha256.convert(payload).bytes;
    final second = sha256.convert(first).bytes;
    final full = Uint8List.fromList([...payload, ...second.sublist(0, 4)]);
    return '$prefix${_base58Encode(full)}';
  }

  static String deriveStandardEqxAddress(List<int> publicKey) {
    final hash20 = RIPEMD160Digest().process(
      Uint8List.fromList(sha256.convert(publicKey).bytes),
    );
    return _encodeNetworkPrefixedAddress(
      prefix: '',
      versionByte: 0x21,
      hash20: hash20,
    );
  }

  static Future<({String address, Uint8List publicKey, Uint8List seed32})>
      deriveEqxSigningKeyPair(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) async {
    if (!isValidMnemonic(mnemonic)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final seed = bip39.mnemonicToSeed(normalizeMnemonic(mnemonic));
    final eqxKey = await ED25519_HD_KEY.derivePath("m/44'/9333'/0'/0'", seed);
    final eqxPub = Uint8List.fromList(
      await ED25519_HD_KEY.getPublicKey(eqxKey.key, false),
    );
    final eqxHash = RIPEMD160Digest().process(
      Uint8List.fromList(sha256.convert(eqxPub).bytes),
    );
    final eqxAddr = _encodeNetworkPrefixedAddress(
      prefix: netConfig.addressPrefix,
      versionByte: netConfig.addressVersionByte,
      hash20: eqxHash,
    );
    return (
      address: eqxAddr,
      publicKey: eqxPub,
      seed32: Uint8List.fromList(eqxKey.key),
    );
  }

  static void validateEquinoxRecipient(
    String recipientAddress, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final error = netConfig.validateRecipientAddressError(recipientAddress);
    if (error != null) {
      throw FormatException(error);
    }
  }

  static Future<Map<String, dynamic>> prepareSignedEquinoxTransfer({
    required String toAddress,
    required int amountAtomic,
    required int nonce,
    EquinoxNetworkConfig? networkConfig,
  }) async {
    final netConfig = networkConfig ?? NetworkController.instance.config;
    validateEquinoxRecipient(toAddress, networkConfig: netConfig);
    if (amountAtomic <= 0) {
      throw ArgumentError.value(
        amountAtomic,
        'amountAtomic',
        'Transfer amount must be positive.',
      );
    }
    final seed = await requireUnlockedSeed();
    final addrs = await deriveAddresses(seed, networkConfig: netConfig);
    final seedBytes = bip39.mnemonicToSeed(normalizeMnemonic(seed));
    final eqxKey =
        await ED25519_HD_KEY.derivePath("m/44'/9333'/0'/0'", seedBytes);
    final keyDigest = sha256.convert(eqxKey.key).bytes;
    final canonical = utf8.encode(
      'EQX_TX_V2|chain_id=${netConfig.chainId}|prefix=${netConfig.addressPrefix}|'
      'from=${addrs.eqxAddress}|to=${toAddress.trim()}|amount=$amountAtomic|nonce=$nonce',
    );
    final authDigest = Hmac(sha256, keyDigest).convert(canonical).toString();
    return <String, dynamic>{
      'chain_id': netConfig.chainId,
      'address_prefix': netConfig.addressPrefix,
      'network': netConfig.network.name,
      'from': addrs.eqxAddress,
      'to': toAddress.trim(),
      'amount_atomic': amountAtomic,
      'nonce': nonce,
      'signature_digest': authDigest,
    };
  }

  static Future<List<ChainBalance>> fetchAllBalances(
    MultiChainAddresses addrs, {
    String? eqxRpcUrl,
    EquinoxNetworkConfig? networkConfig,
    http.Client? eqxHttpClient,
  }) async {
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final targetEqxRpcUrl = eqxRpcUrl ?? netConfig.rpcUrl;
    final results = await Future.wait<ChainBalance>([
      _fetchEvmBalance('Ethereum', 'ETH', addrs.evmAddress),
      _fetchEvmBalance('BNB Smart Chain', 'BNB', addrs.evmAddress),
      _fetchEvmBalance('Polygon', 'POL', addrs.evmAddress),
      _fetchEvmBalance('Base', 'ETH', addrs.evmAddress),
      _fetchEvmBalance('Arbitrum One', 'ETH', addrs.evmAddress),
      _fetchEvmBalance('Optimism', 'ETH', addrs.evmAddress),
      _fetchEvmBalance('Avalanche C-Chain', 'AVAX', addrs.evmAddress),
      _fetchErc20Balance(
        'BNB Smart Chain USDT',
        addrs.evmAddress,
        _evmMainnetRpcs['BNB Smart Chain']!,
        _bscUsdtContract,
        18,
      ),
      _fetchErc20Balance(
        'Polygon USDT',
        addrs.evmAddress,
        _evmMainnetRpcs['Polygon']!,
        _polygonUsdtContract,
        6,
      ),
      _fetchSolanaBalance(addrs.solanaAddress),
      fetchEqxBalance(
        addrs,
        eqxRpcUrl: targetEqxRpcUrl,
        networkConfig: netConfig,
        httpClient: eqxHttpClient,
      ),
      _fetchBitcoinBalance(addrs.bitcoinAddress),
      Future.value(
        ChainBalance(
          chainName: 'TRON',
          symbol: 'TRX',
          address: '',
          balance: '—',
          status: 'Coming soon',
        ),
      ),
    ]);
    return results;
  }

  static Future<ChainBalance> fetchEqxBalance(
    MultiChainAddresses addrs, {
    String? eqxRpcUrl,
    EquinoxNetworkConfig? networkConfig,
    http.Client? httpClient,
  }) {
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final targetEqxRpcUrl = eqxRpcUrl ?? netConfig.rpcUrl;
    return _fetchEqxBalance(
      addrs.eqxAddress,
      targetEqxRpcUrl,
      netConfig,
      standardAddress: addrs.standardEqxAddress,
      httpClient: httpClient,
    );
  }

  static Future<ChainBalance> _fetchEvmBalance(
    String name,
    String symbol,
    String address,
  ) async {
    try {
      final res = await http
          .post(
            Uri.parse(_evmMainnetRpcs[name]!),
            headers: const {'Content-Type': 'application/json'},
            body: jsonEncode({
              'jsonrpc': '2.0',
              'method': 'eth_getBalance',
              'params': [address, 'latest'],
              'id': 1,
            }),
          )
          .timeout(const Duration(seconds: 5));
      if (res.statusCode == 200) {
        final decoded = jsonDecode(res.body);
        if (decoded is! Map<String, dynamic> ||
            decoded.containsKey('error') ||
            decoded['result'] is! String ||
            !RegExp(r'^0x[0-9a-fA-F]+$')
                .hasMatch(decoded['result'] as String)) {
          throw const FormatException('Invalid eth_getBalance result.');
        }
        final hexVal = decoded['result'] as String;
        final wei = BigInt.parse(hexVal.replaceFirst('0x', ''), radix: 16);
        return ChainBalance(
          chainName: name,
          symbol: symbol,
          address: address,
          balance: _formatTokenAmount(wei, 18),
          status: 'Live RPC',
        );
      }
    } catch (_) {}
    return ChainBalance(
      chainName: name,
      symbol: symbol,
      address: address,
      balance: '—',
      status: 'Offline',
    );
  }

  static Future<ChainBalance> _fetchErc20Balance(
    String name,
    String address,
    String rpcUrl,
    String tokenContract,
    int decimals,
  ) async {
    try {
      final cleanAddress =
          address.replaceFirst(RegExp(r'^0x'), '').toLowerCase();
      final res = await http
          .post(
            Uri.parse(rpcUrl),
            headers: const {'Content-Type': 'application/json'},
            body: jsonEncode({
              'jsonrpc': '2.0',
              'method': 'eth_call',
              'params': [
                {
                  'to': tokenContract,
                  'data': '0x70a08231${cleanAddress.padLeft(64, '0')}',
                },
                'latest',
              ],
              'id': 1,
            }),
          )
          .timeout(const Duration(seconds: 8));
      if (res.statusCode == 200) {
        final decoded = jsonDecode(res.body);
        if (decoded is! Map<String, dynamic> ||
            decoded.containsKey('error') ||
            decoded['result'] is! String ||
            !RegExp(r'^0x[0-9a-fA-F]+$')
                .hasMatch(decoded['result'] as String)) {
          throw const FormatException('Invalid eth_call result.');
        }
        final rawBalance = decoded['result'] as String;
        final balance = BigInt.parse(
          rawBalance.replaceFirst('0x', ''),
          radix: 16,
        );
        return ChainBalance(
          chainName: name,
          symbol: 'USDT',
          address: address,
          balance: _formatTokenAmount(balance, decimals),
          status: 'Live RPC',
        );
      }
    } catch (_) {}
    return ChainBalance(
      chainName: name,
      symbol: 'USDT',
      address: address,
      balance: '—',
      status: 'Offline',
    );
  }

  static Future<ChainBalance> _fetchBitcoinBalance(String address) async {
    try {
      final res = await http
          .get(Uri.parse('$_bitcoinApiBase/address/$address'))
          .timeout(const Duration(seconds: 10));
      if (res.statusCode == 200) {
        final data = jsonDecode(res.body) as Map<String, dynamic>;
        final chainStats = data['chain_stats'] as Map<String, dynamic>;
        final mempoolStats = data['mempool_stats'] as Map<String, dynamic>;
        final sats = (chainStats['funded_txo_sum'] as num).toInt() -
            (chainStats['spent_txo_sum'] as num).toInt() +
            (mempoolStats['funded_txo_sum'] as num).toInt() -
            (mempoolStats['spent_txo_sum'] as num).toInt();
        if (sats < 0) {
          throw const FormatException('Invalid Bitcoin balance result.');
        }
        return ChainBalance(
          chainName: 'Bitcoin',
          symbol: 'BTC',
          address: address,
          balance: _formatTokenAmount(BigInt.from(sats), 8, precision: 8),
          status: 'Live API',
        );
      }
    } catch (_) {}
    return ChainBalance(
      chainName: 'Bitcoin',
      symbol: 'BTC',
      address: address,
      balance: '—',
      status: 'Offline',
    );
  }

  static String _formatTokenAmount(
    BigInt amount,
    int decimals, {
    int precision = 6,
  }) {
    final divisor = BigInt.from(10).pow(decimals);
    final whole = amount ~/ divisor;
    final displayedDecimals = decimals < precision ? decimals : precision;
    final fraction = (amount % divisor)
        .toString()
        .padLeft(decimals, '0')
        .substring(0, displayedDecimals);
    return '$whole.${fraction.padRight(displayedDecimals, '0')}';
  }

  static const List<String> _solanaRpcEndpoints = [
    'https://solana-rpc.publicnode.com',
    'https://solana-rpc.publicnode.com',
  ];

  static Future<ChainBalance> _fetchSolanaBalance(String address) async {
    for (final rpcUrl in _solanaRpcEndpoints) {
      try {
        final res = await http
            .post(
              Uri.parse(rpcUrl),
              headers: const {'Content-Type': 'application/json'},
              body: jsonEncode({
                'jsonrpc': '2.0',
                'id': 1,
                'method': 'getBalance',
                'params': [address],
              }),
            )
            .timeout(const Duration(seconds: 5));
        if (res.statusCode == 200) {
          final decoded = jsonDecode(res.body);
          if (decoded is! Map<String, dynamic> ||
              decoded.containsKey('error') ||
              decoded['result'] is! Map<String, dynamic> ||
              (decoded['result'] as Map<String, dynamic>)['value'] is! int ||
              ((decoded['result'] as Map<String, dynamic>)['value'] as int) <
                  0) {
            throw const FormatException('Invalid getBalance result.');
          }
          final lamports =
              (decoded['result'] as Map<String, dynamic>)['value'] as int;
          final sol = lamports / 1e9;
          return ChainBalance(
            chainName: 'Solana',
            symbol: 'SOL',
            address: address,
            balance: sol.toStringAsFixed(6),
            status: 'Live RPC',
          );
        }
      } catch (_) {
        // Try next endpoint
      }
    }
    return ChainBalance(
      chainName: 'Solana',
      symbol: 'SOL',
      address: address,
      balance: '—',
      status: 'Offline',
    );
  }

  static Future<String?> _queryEqxBalanceForAddress(
    http.Client client,
    String rpcUrl,
    String address,
  ) async {
    final trimmed = address.trim();
    if (trimmed.isEmpty) return null;
    final res = await client
        .post(
          Uri.parse(rpcUrl),
          headers: const {'Content-Type': 'application/json'},
          body: jsonEncode({
            'jsonrpc': '2.0',
            'id': 1,
            'method': 'eqx_getBalance',
            'params': [trimmed],
          }),
        )
        .timeout(NetworkController.defaultRpcRequestTimeout);
    if (res.statusCode != 200) {
      return null;
    }
    final decoded = jsonDecode(res.body);
    if (decoded is! Map<String, dynamic> ||
        decoded.containsKey('error') ||
        decoded['result'] is! Map<String, dynamic>) {
      return null;
    }
    return EquinoxRpcService.parseBalanceEqx(
      decoded['result'] as Map<String, dynamic>,
    );
  }

  static Future<ChainBalance> _fetchEqxBalance(
    String address,
    String rpcUrl,
    EquinoxNetworkConfig netConfig, {
    String standardAddress = '',
    http.Client? httpClient,
  }) async {
    final client = httpClient ?? http.Client();
    final ownsClient = httpClient == null;
    try {
      String? bal;
      try {
        bal = await _queryEqxBalanceForAddress(client, rpcUrl, address);
      } catch (_) {}

      final parsedPrimary = bal == null ? null : double.tryParse(bal);
      final shouldCheckStandard = standardAddress.trim().isNotEmpty &&
          standardAddress.trim() != address.trim() &&
          (parsedPrimary == null || parsedPrimary == 0);
      if (shouldCheckStandard) {
        try {
          final stdBal = await _queryEqxBalanceForAddress(
            client,
            rpcUrl,
            standardAddress,
          );
          if (stdBal != null) {
            final parsedStd = double.tryParse(stdBal) ?? 0;
            if (bal == null || parsedStd > 0) {
              bal = stdBal;
            }
          }
        } catch (_) {}
      }

      if (bal != null) {
        return ChainBalance(
          chainName: netConfig.name,
          symbol: netConfig.symbol,
          address: address,
          balance: bal,
          status: 'Live RPC (${netConfig.chainId})',
        );
      }
    } finally {
      if (ownsClient) {
        client.close();
      }
    }
    return ChainBalance(
      chainName: netConfig.name,
      symbol: netConfig.symbol,
      address: address,
      balance: '—',
      status: 'Node Standby (${netConfig.chainId})',
    );
  }

  static String _base58Encode(Uint8List bytes) {
    const alphabet =
        '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
    BigInt intData = BigInt.zero;
    for (final b in bytes) {
      intData = (intData << 8) | BigInt.from(b);
    }
    final sb = StringBuffer();
    final base = BigInt.from(58);
    while (intData > BigInt.zero) {
      final rem = (intData % base).toInt();
      intData = intData ~/ base;
      sb.write(alphabet[rem]);
    }
    for (final b in bytes) {
      if (b == 0) {
        sb.write(alphabet[0]);
      } else {
        break;
      }
    }
    return sb.toString().split('').reversed.join();
  }

  static String _encodeSegwitAddress(
    String hrp,
    int witnessVersion,
    List<int> witnessProgram,
  ) {
    const charset = 'qpzry9x8gf2tvdw0s3jn54khce6mua7l';
    final data = [
      witnessVersion,
      ..._convertBits(witnessProgram, 8, 5, true),
    ];
    final values = [
      ..._expandHrp(hrp),
      ...data,
      0,
      0,
      0,
      0,
      0,
      0,
    ];
    final polymod = _bech32Polymod(values) ^ 1;
    final checksum = List<int>.generate(
      6,
      (index) => (polymod >> (5 * (5 - index))) & 31,
    );
    return '${hrp}1${[
      ...data,
      ...checksum
    ].map((value) => charset[value]).join()}';
  }

  static List<int> _expandHrp(String hrp) => [
        ...hrp.codeUnits.map((value) => value >> 5),
        0,
        ...hrp.codeUnits.map((value) => value & 31),
      ];

  static int _bech32Polymod(List<int> values) {
    const generators = [
      0x3b6a57b2,
      0x26508e6d,
      0x1ea119fa,
      0x3d4233dd,
      0x2a1462b3
    ];
    var checksum = 1;
    for (final value in values) {
      final top = checksum >> 25;
      checksum = ((checksum & 0x1ffffff) << 5) ^ value;
      for (var index = 0; index < generators.length; index++) {
        if (((top >> index) & 1) != 0) checksum ^= generators[index];
      }
    }
    return checksum;
  }

  static List<int> _convertBits(
    List<int> values,
    int fromBits,
    int toBits,
    bool pad,
  ) {
    var accumulator = 0;
    var bits = 0;
    final output = <int>[];
    final maxValue = (1 << toBits) - 1;
    final maxAccumulator = (1 << (fromBits + toBits - 1)) - 1;
    for (final value in values) {
      if (value < 0 || (value >> fromBits) != 0) {
        throw const FormatException('Invalid witness program value.');
      }
      accumulator = ((accumulator << fromBits) | value) & maxAccumulator;
      bits += fromBits;
      while (bits >= toBits) {
        bits -= toBits;
        output.add((accumulator >> bits) & maxValue);
      }
    }
    if (pad) {
      if (bits > 0) output.add((accumulator << (toBits - bits)) & maxValue);
    } else if (bits >= fromBits ||
        ((accumulator << (toBits - bits)) & maxValue) != 0) {
      throw const FormatException('Invalid witness program padding.');
    }
    return output;
  }
}
