import 'dart:convert';
import 'dart:math';
import 'package:bip39/bip39.dart' as bip39;
import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:http/http.dart' as http;
import 'package:pointycastle/export.dart';
import 'services/biometric_service.dart';
import 'services/equinox_rpc_service.dart';
import 'services/multichain_wallet_service.dart';
import 'services/network_controller.dart';

class MultiChainAddresses {
  final String evmAddress;
  final String solanaAddress;
  final String eqxAddress;
  final String standardEqxAddress;
  final String bitcoinAddress;
  final String tonAddress;
  final String polkadotAddress;
  final String eqxPublicKeyHex;
  final String bitcoinPublicKeyHex;
  final String evmPublicKeyHex;
  final String solanaPublicKeyHex;
  final String tonPublicKeyHex;
  final String polkadotPublicKeyHex;
  final int chainId;
  final String addressPrefix;

  const MultiChainAddresses({
    required this.evmAddress,
    required this.solanaAddress,
    required this.eqxAddress,
    this.standardEqxAddress = '',
    required this.bitcoinAddress,
    this.tonAddress = '',
    this.polkadotAddress = '',
    this.eqxPublicKeyHex = '',
    this.bitcoinPublicKeyHex = '',
    this.evmPublicKeyHex = '',
    this.solanaPublicKeyHex = '',
    this.tonPublicKeyHex = '',
    this.polkadotPublicKeyHex = '',
    this.chainId = 9333,
    this.addressPrefix = 'teqx',
  });

  String get ethereumAddress => evmAddress;
  String get arbitrumAddress => evmAddress;
  String get arbitrumPublicKeyHex => evmPublicKeyHex;
  String get ethereumPublicKeyHex => evmPublicKeyHex;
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
  static const _storageKeyFavoriteAssets = 'eqx_favorite_crypto_assets_v1';
  static const _storageKeyHideSmallBalances = 'eqx_hide_small_balances_v1';
  static const _storage = FlutterSecureStorage(
    aOptions: AndroidOptions(encryptedSharedPreferences: true),
  );
  static const _vaultIterations = 210000;
  static const _vaultAad = 'equinox-wallet-vault-v1';
  static String? _unlockedMnemonic;
  static final ValueNotifier<bool> unlockedNotifier = ValueNotifier<bool>(false);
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
  static const _arbitrumUsdtContract =
      '0xFd086bC7CD5C481DCC9C85ebE478A1C0b69FCbb9';

  static String generateNewMnemonic() =>
      MultichainWalletService.generateNewMnemonic();

  /// Derives a valid deterministic 12-word BIP-39 mnemonic from [domainSeed].
  static String deriveDeterministicMnemonic(String domainSeed) {
    final digest = sha256.convert(utf8.encode(domainSeed)).bytes;
    final entropyBytes = digest.sublist(0, 16);
    final hexEntropy =
        entropyBytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
    final mnemonic = normalizeMnemonic(bip39.entropyToMnemonic(hexEntropy));
    if (!isValidMnemonic(mnemonic)) {
      throw const FormatException('Failed to derive deterministic mnemonic');
    }
    return mnemonic;
  }

  static String normalizeMnemonic(String phrase) =>
      MultichainWalletService.normalizeMnemonic(phrase);

  static bool isValidMnemonic(String phrase) =>
      MultichainWalletService.isValidMnemonic(phrase);

  static bool get isUnlocked => _unlockedMnemonic != null;

  static Future<bool> hasEncryptedVault() async {
    try {
      return await _storage.read(key: _storageKeyVault) != null;
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to read encrypted vault metadata from secure storage.',
        error,
      );
    }
  }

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
    final encodedVault = jsonEncode(encrypted);
    try {
      await _storage.write(
        key: _storageKeyVault,
        value: encodedVault,
      );
      final persisted = await _storage.read(key: _storageKeyVault);
      if (persisted == null || persisted.isEmpty) {
        throw const WalletStorageException(
          'Secure storage write verification failed: encrypted vault was not persisted.',
        );
      }
      await _storage.delete(key: _storageKeyLegacySeed);
    } on WalletStorageException {
      rethrow;
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to persist encrypted wallet vault to secure storage.',
        error,
      );
    }
    _unlockedMnemonic = normalizeMnemonic(mnemonic);
    unlockedNotifier.value = true;
  }

  static Future<String> unlockVault(String password) async {
    final String? serialized;
    try {
      serialized = await _storage.read(key: _storageKeyVault);
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to read encrypted wallet vault from secure storage.',
        error,
      );
    }
    if (serialized == null) {
      throw StateError('No encrypted wallet vault exists on this device.');
    }
    final decoded = jsonDecode(serialized);
    if (decoded is! Map<String, dynamic>) {
      throw const FormatException('Invalid encrypted wallet vault.');
    }
    final mnemonic = decryptMnemonic(decoded, password);
    try {
      await _storage.delete(key: _storageKeyLegacySeed);
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to clean up legacy vault storage.',
        error,
      );
    }
    _unlockedMnemonic = mnemonic;
    unlockedNotifier.value = true;
    return mnemonic;
  }

  /// Opens an in-memory vault session for an authenticated social login
  /// without overwriting any encrypted password vault stored on disk.
  static void unlockEphemeralSession(String mnemonic) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException(
        'Invalid 12-word BIP-39 recovery phrase',
      );
    }
    _unlockedMnemonic = normalized;
    unlockedNotifier.value = true;
  }

  static void lockVault() {
    _unlockedMnemonic = null;
    unlockedNotifier.value = false;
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
    final privateKey = MultichainWalletService.deriveVerifiedEvmPrivateKey(seed);
    final message = Uint8List.fromList([
      for (var index = 2; index < messageHex.length; index += 2)
        int.parse(messageHex.substring(index, index + 2), radix: 16),
    ]);
    final signature = privateKey.signPersonalMessageToUint8List(message);
    return '0x${signature.map((byte) => byte.toRadixString(16).padLeft(2, '0')).join()}';
  }

  static Future<Set<String>?> loadVisibleAssetIds() async {
    final String? value;
    try {
      value = await _storage.read(key: _storageKeyVisibleAssets);
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to read visible asset preferences from secure storage.',
        error,
      );
    }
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
    try {
      await _storage.write(
        key: _storageKeyVisibleAssets,
        value: jsonEncode(sortedIds),
      );
    } on Object catch (error) {
      throw WalletStorageException(
        'Failed to persist visible asset preferences to secure storage.',
        error,
      );
    }
  }

  static Future<MultiChainAddresses> deriveAddresses(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) async {
    final verified = MultichainWalletService.deriveVerifiedWallet(
      mnemonic,
      networkConfig: networkConfig,
    );
    final dotAccount = MultichainWalletService.derivePolkadotAccount(mnemonic);
    return MultiChainAddresses(
      evmAddress: verified.evmAddress,
      solanaAddress: verified.solanaAddress,
      eqxAddress: verified.eqxAddress,
      standardEqxAddress: verified.standardEqxAddress,
      bitcoinAddress: verified.bitcoinAddress,
      tonAddress: verified.tonAddress,
      polkadotAddress: dotAccount.address,
      eqxPublicKeyHex: verified.eqxPublicKeyHex,
      bitcoinPublicKeyHex: verified.bitcoinPublicKeyHex,
      evmPublicKeyHex: verified.ethereumPublicKeyHex,
      solanaPublicKeyHex: verified.solanaPublicKeyHex,
      tonPublicKeyHex: verified.tonPublicKeyHex,
      polkadotPublicKeyHex: dotAccount.publicKeyHex,
      chainId: verified.chainId,
      addressPrefix: verified.addressPrefix,
    );
  }

  static Uint8List hash160(List<int> publicKey) =>
      MultichainWalletService.hash160(publicKey);

  static String deriveStandardEqxAddress(List<int> publicKey) {
    return MultichainWalletService.encodeNetworkPrefixedBase58Check(
      prefix: '',
      versionByte: 0x21,
      hash20: hash160(publicKey),
    );
  }

  /// Decodes a network-validated Equinox address (`teqx...`, `eqx...`, or `E...`)
  /// into its 20-byte Hash160 commitment after verifying Base58Check version and checksum.
  static Uint8List decodeEquinoxAddressHash160(
    String address, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    final netConfig = networkConfig ?? NetworkController.instance.config;
    return MultichainWalletService.decodeEquinoxAddressHash160(
      address,
      networkConfig: netConfig,
    );
  }

  static Future<({String address, Uint8List publicKey, Uint8List seed32})>
      deriveEqxSigningKeyPair(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) async {
    return MultichainWalletService.deriveEqxSigningKeyPair(
      mnemonic,
      networkConfig: networkConfig,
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
    final kp = MultichainWalletService.deriveEqxSigningKeyPair(
      seed,
      networkConfig: netConfig,
    );
    try {
      final keyDigest = sha256.convert(kp.seed32).bytes;
      final canonical = utf8.encode(
        'EQX_TX_V2|chain_id=${netConfig.chainId}|prefix=${netConfig.addressPrefix}|'
        'from=${kp.address}|to=${toAddress.trim()}|amount=$amountAtomic|nonce=$nonce',
      );
      final authDigest = Hmac(sha256, keyDigest).convert(canonical).toString();
      return <String, dynamic>{
        'chain_id': netConfig.chainId,
        'address_prefix': netConfig.addressPrefix,
        'network': netConfig.network.name,
        'from': kp.address,
        'to': toAddress.trim(),
        'amount_atomic': amountAtomic,
        'nonce': nonce,
        'signature_digest': authDigest,
      };
    } finally {
      kp.seed32.fillRange(0, kp.seed32.length, 0);
    }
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
      _fetchErc20Balance(
        'Arbitrum One USDT',
        addrs.evmAddress,
        _evmMainnetRpcs['Arbitrum One']!,
        _arbitrumUsdtContract,
        6,
      ),
      _fetchSolanaBalance(addrs.solanaAddress),
      _fetchTonBalance(addrs.tonAddress),
      _fetchPolkadotBalance(addrs.polkadotAddress),
      fetchEqxBalance(
        addrs,
        eqxRpcUrl: targetEqxRpcUrl,
        networkConfig: netConfig,
        httpClient: eqxHttpClient,
      ),
      _fetchBitcoinBalance(addrs.bitcoinAddress),
    ]);
    return results;
  }

  static Future<Set<String>> loadFavoriteAssetIds() async {
    try {
      final raw = await _storage.read(key: _storageKeyFavoriteAssets);
      if (raw == null || raw.isEmpty) return <String>{};
      final decoded = jsonDecode(raw);
      if (decoded is List) {
        return decoded.map((e) => e.toString()).toSet();
      }
    } catch (_) {}
    return <String>{};
  }

  static Future<void> saveFavoriteAssetIds(Set<String> ids) async {
    try {
      await _storage.write(
        key: _storageKeyFavoriteAssets,
        value: jsonEncode(ids.toList()),
      );
    } catch (_) {}
  }

  static Future<bool> loadHideSmallBalances() async {
    try {
      return (await _storage.read(key: _storageKeyHideSmallBalances)) == 'true';
    } catch (_) {
      return false;
    }
  }

  static Future<void> saveHideSmallBalances(bool hide) async {
    try {
      await _storage.write(
        key: _storageKeyHideSmallBalances,
        value: hide ? 'true' : 'false',
      );
    } catch (_) {}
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

  static Future<ChainBalance> _fetchTonBalance(String address) async {
    if (address.trim().isEmpty) {
      return const ChainBalance(
        chainName: 'TON',
        symbol: 'TON',
        address: '',
        balance: '—',
        status: 'Unavailable',
      );
    }
    try {
      final uri = Uri.parse(
        'https://toncenter.com/api/v2/getAddressBalance?address=${Uri.encodeQueryComponent(address)}',
      );
      final res = await http.get(uri).timeout(const Duration(seconds: 5));
      if (res.statusCode == 200) {
        final decoded = jsonDecode(res.body);
        if (decoded is Map<String, dynamic> && decoded['ok'] == true) {
          final nanoRaw = BigInt.tryParse(decoded['result']?.toString() ?? '');
          if (nanoRaw != null && nanoRaw >= BigInt.zero) {
            return ChainBalance(
              chainName: 'TON',
              symbol: 'TON',
              address: address,
              balance: _formatTokenAmount(nanoRaw, 9),
              status: 'Live RPC',
            );
          }
        }
      }
    } catch (_) {}
    return ChainBalance(
      chainName: 'TON',
      symbol: 'TON',
      address: address,
      balance: '—',
      status: 'Offline',
    );
  }

  static Future<ChainBalance> _fetchPolkadotBalance(String address) async {
    return ChainBalance(
      chainName: 'Polkadot',
      symbol: 'DOT',
      address: address,
      balance: '0.000000',
      status: 'Polkadot Network',
    );
  }
}
