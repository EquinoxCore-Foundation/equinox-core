import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';

import 'package:bip32/bip32.dart' as bip32;
import 'package:bip39/bip39.dart' as bip39;
import 'package:crypto/crypto.dart';
import 'package:pointycastle/export.dart';
import 'package:web3dart/crypto.dart';
import 'package:web3dart/web3dart.dart';

import 'eqx_ed25519.dart';
import 'network_controller.dart';

/// Thrown when CSPRNG entropy generation or BIP-39 mnemonic validation fails.
class WalletEntropyException implements Exception {
  final String message;

  const WalletEntropyException(this.message);

  @override
  String toString() => 'WalletEntropyException: $message';
}

/// Thrown when secure storage read/write/delete fails. Never falls back to a dummy seed.
class WalletStorageException implements Exception {
  final String message;
  final Object? cause;

  const WalletStorageException(this.message, [this.cause]);

  @override
  String toString() =>
      cause == null ? 'WalletStorageException: $message' : 'WalletStorageException: $message ($cause)';
}

/// Thrown when Sign-Before-Display cryptographic verification or checksum validation fails.
/// Displaying or returning deposit addresses MUST be blocked when this is thrown.
class CryptographicSelfTestException implements Exception {
  final String chain;
  final String message;

  const CryptographicSelfTestException(this.chain, this.message);

  @override
  String toString() => 'CryptographicSelfTestException [$chain]: $message';
}

/// Supported Layer-1 & Layer-2 networks derived from the unified BIP-39 master seed.
enum SupportedChainNetwork {
  equinox,
  bitcoin,
  ethereum,
  arbitrum,
  solana,
  ton,
}

/// Public address and public-key descriptor for a single derived blockchain network.
class ChainAccountDescriptor {
  final SupportedChainNetwork network;
  final String networkName;
  final String symbol;
  final String derivationPath;
  final String curve;
  final String address;
  final Uint8List publicKeyBytes;

  const ChainAccountDescriptor({
    required this.network,
    required this.networkName,
    required this.symbol,
    required this.derivationPath,
    required this.curve,
    required this.address,
    required this.publicKeyBytes,
  });

  String get publicKeyHex =>
      publicKeyBytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
}

/// Verified multi-chain deposit addresses and public keys derived from a single BIP-39 master seed.
/// Private keys are never retained on this model.
class DerivedMultichainWallet {
  final String eqxAddress;
  final String standardEqxAddress;
  final String bitcoinAddress;
  final String evmAddress;
  final String solanaAddress;
  final String tonAddress;
  final Uint8List eqxPublicKey;
  final Uint8List bitcoinPublicKey;
  final Uint8List evmPublicKey;
  final Uint8List solanaPublicKey;
  final Uint8List tonPublicKey;
  final int chainId;
  final String addressPrefix;
  final bool selfTestPassed;

  DerivedMultichainWallet({
    required this.eqxAddress,
    required this.standardEqxAddress,
    required this.bitcoinAddress,
    required this.evmAddress,
    required this.solanaAddress,
    required this.tonAddress,
    Uint8List? eqxPublicKey,
    Uint8List? bitcoinPublicKey,
    Uint8List? evmPublicKey,
    Uint8List? solanaPublicKey,
    Uint8List? tonPublicKey,
    required this.chainId,
    required this.addressPrefix,
    required this.selfTestPassed,
  })  : eqxPublicKey = eqxPublicKey ?? Uint8List(0),
        bitcoinPublicKey = bitcoinPublicKey ?? Uint8List(0),
        evmPublicKey = evmPublicKey ?? Uint8List(0),
        solanaPublicKey = solanaPublicKey ?? Uint8List(0),
        tonPublicKey = tonPublicKey ?? Uint8List(0);

  /// Ethereum & Arbitrum (plus ERC-20 / Arbitrum USDT) share the BIP-44 EVM address & public key.
  String get ethereumAddress => evmAddress;
  String get arbitrumAddress => evmAddress;
  Uint8List get ethereumPublicKey => evmPublicKey;
  Uint8List get arbitrumPublicKey => evmPublicKey;

  /// Solana native & USDT-SPL share the SLIP-0010 Solana address.
  String get usdtSplAddress => solanaAddress;

  /// TON native & USDT-TON share the Wallet v4R2 non-bounceable `UQ...` address.
  String get usdtTonAddress => tonAddress;

  static String _toHex(Uint8List bytes) =>
      bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

  String get eqxPublicKeyHex => _toHex(eqxPublicKey);
  String get bitcoinPublicKeyHex => _toHex(bitcoinPublicKey);
  String get ethereumPublicKeyHex => _toHex(evmPublicKey);
  String get arbitrumPublicKeyHex => _toHex(evmPublicKey);
  String get solanaPublicKeyHex => _toHex(solanaPublicKey);
  String get tonPublicKeyHex => _toHex(tonPublicKey);

  /// Unified 6-network account descriptors (address + public key + derivation metadata).
  Map<SupportedChainNetwork, ChainAccountDescriptor> get accounts => {
        SupportedChainNetwork.equinox: ChainAccountDescriptor(
          network: SupportedChainNetwork.equinox,
          networkName: 'Equinox',
          symbol: addressPrefix == 'teqx' ? 'tEQX' : 'EQX',
          derivationPath: MultichainWalletService.eqxDerivationPath,
          curve: 'SLIP-0010 Ed25519',
          address: eqxAddress,
          publicKeyBytes: eqxPublicKey,
        ),
        SupportedChainNetwork.bitcoin: ChainAccountDescriptor(
          network: SupportedChainNetwork.bitcoin,
          networkName: 'Bitcoin',
          symbol: 'BTC',
          derivationPath: MultichainWalletService.btcDerivationPath,
          curve: 'BIP-84 secp256k1',
          address: bitcoinAddress,
          publicKeyBytes: bitcoinPublicKey,
        ),
        SupportedChainNetwork.ethereum: ChainAccountDescriptor(
          network: SupportedChainNetwork.ethereum,
          networkName: 'Ethereum',
          symbol: 'ETH',
          derivationPath: MultichainWalletService.evmDerivationPath,
          curve: 'BIP-44 secp256k1',
          address: ethereumAddress,
          publicKeyBytes: evmPublicKey,
        ),
        SupportedChainNetwork.arbitrum: ChainAccountDescriptor(
          network: SupportedChainNetwork.arbitrum,
          networkName: 'Arbitrum One',
          symbol: 'ARB / USDT',
          derivationPath: MultichainWalletService.evmDerivationPath,
          curve: 'BIP-44 secp256k1',
          address: arbitrumAddress,
          publicKeyBytes: evmPublicKey,
        ),
        SupportedChainNetwork.solana: ChainAccountDescriptor(
          network: SupportedChainNetwork.solana,
          networkName: 'Solana',
          symbol: 'SOL',
          derivationPath: MultichainWalletService.solDerivationPath,
          curve: 'SLIP-0010 Ed25519',
          address: solanaAddress,
          publicKeyBytes: solanaPublicKey,
        ),
        SupportedChainNetwork.ton: ChainAccountDescriptor(
          network: SupportedChainNetwork.ton,
          networkName: 'TON',
          symbol: 'TON',
          derivationPath: MultichainWalletService.tonDerivationPath,
          curve: 'SLIP-0010 Ed25519 (v4R2)',
          address: tonAddress,
          publicKeyBytes: tonPublicKey,
        ),
      };

  List<ChainAccountDescriptor> get accountList =>
      accounts.values.toList(growable: false);
}

/// Hardened multi-chain HD key derivation, checksum encoding, and Sign-Before-Display
/// cryptographic verification service.
class MultichainWalletService {
  MultichainWalletService._();

  static const String eqxDerivationPath = "m/44'/9333'/0'/0'";
  static const String btcDerivationPath = "m/84'/0'/0'/0/0";
  static const String evmDerivationPath = "m/44'/60'/0'/0/0";
  static const String solDerivationPath = "m/44'/501'/0'/0'";
  static const String tonDerivationPath = "m/44'/607'/0'";
  static const String dotDerivationPath = "m/44'/354'/0'/0'";

  /// Derives a deterministic Polkadot (DOT) SS58 prefix-0 address from [mnemonic]
  /// using SLIP-0010 Ed25519 (`m/44'/354'/0'/0'`) and Blake2b-512 SS58 checksum.
  static ({String address, String publicKeyHex}) derivePolkadotAccount(
    String mnemonic,
  ) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }
    final masterSeed = bip39.mnemonicToSeed(normalized);
    final dotKey = deriveSlip0010Ed25519Path(dotDerivationPath, masterSeed);
    final dotPub = EquinoxEd25519.publicKeyFromSeed(dotKey.key);
    final payload = Uint8List.fromList([0x00, ...dotPub]);
    final ss58Pre = Uint8List.fromList([...utf8.encode('SS58PRE'), ...payload]);
    final digest = Blake2bDigest(digestSize: 64);
    final hash = Uint8List(64);
    digest.update(ss58Pre, 0, ss58Pre.length);
    digest.doFinal(hash, 0);
    final full = Uint8List.fromList([...payload, hash[0], hash[1]]);
    final address = base58Encode(full);
    dotKey.key.fillRange(0, dotKey.key.length, 0);
    masterSeed.fillRange(0, masterSeed.length, 0);
    return (
      address: address,
      publicKeyHex: dotPub.map((b) => b.toRadixString(16).padLeft(2, '0')).join(),
    );
  }

  static const String _base58Alphabet =
      '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
  static const String _bech32Charset = 'qpzry9x8gf2tvdw0s3jn54khce6mua7l';
  static const int _hardenedOffset = 0x80000000;

  // Official TON Wallet v4R2 code cell representation hash and depth (ton-org/wallet-contract).
  static const String _tonV4R2CodeHashHex =
      'feb5ff6820e2ff0d9483e7e0d62c817d846789fb4ae580c878866d959dabd5c0';
  static const int _tonV4R2CodeDepth = 7;
  static const int _tonV4R2DefaultWalletId = 698983191; // 0x29a9a317
  static const int _tonNonBounceableMainnetTag = 0x51;
  static const int _tonBounceableMainnetTag = 0x11;

  static final ECDomainParameters _secp256k1 = ECCurve_secp256k1();

  /// Generates a fresh 12-word BIP-39 mnemonic strictly using Dart's [Random.secure]
  /// over the full 0..255 byte range (avoiding `bip39.generateMnemonic`'s `nextInt(255)` defect).
  static String generateNewMnemonic({Random? secureRandom}) {
    final rng = secureRandom ?? Random.secure();
    final entropy = Uint8List(16);
    try {
      for (var i = 0; i < entropy.length; i++) {
        entropy[i] = rng.nextInt(256);
      }
      var nonZero = false;
      for (final b in entropy) {
        if (b != 0) {
          nonZero = true;
          break;
        }
      }
      if (!nonZero) {
        throw const WalletEntropyException(
          'CSPRNG produced degenerate all-zero entropy.',
        );
      }
      final hexEntropy =
          entropy.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
      final mnemonic = normalizeMnemonic(bip39.entropyToMnemonic(hexEntropy));
      if (!isValidMnemonic(mnemonic)) {
        throw const WalletEntropyException(
          'Generated mnemonic failed BIP-39 checksum validation.',
        );
      }
      return mnemonic;
    } finally {
      _zeroize(entropy);
    }
  }

  static String normalizeMnemonic(String phrase) =>
      phrase.trim().toLowerCase().split(RegExp(r'\s+')).where((w) => w.isNotEmpty).join(' ');

  static bool isValidMnemonic(String phrase) {
    final normalized = normalizeMnemonic(phrase);
    if (normalized.isEmpty) return false;
    final words = normalized.split(' ');
    return words.length == 12 && bip39.validateMnemonic(normalized);
  }

  /// Derives all multi-chain deposit addresses from [mnemonic] AND executes the
  /// Sign-Before-Display cryptographic self-test for every chain before returning.
  ///
  /// Throws [FormatException] for invalid mnemonics or [CryptographicSelfTestException]
  /// if any chain fails address checksum or in-memory sign/verify checks.
  static DerivedMultichainWallet deriveVerifiedWallet(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }

    final netConfig = networkConfig ?? NetworkController.instance.config;
    final masterSeed = bip39.mnemonicToSeed(normalized);

    try {
      final rootSecp = bip32.BIP32.fromSeed(masterSeed);

      // 1. Equinox (EQX): m/44'/9333'/0'/0' (SLIP-0010 Ed25519 -> Base58Check Hash160)
      final eqxKey = deriveSlip0010Ed25519Path(eqxDerivationPath, masterSeed);
      final eqxPub = EquinoxEd25519.publicKeyFromSeed(eqxKey.key);
      final eqxHash = hash160(eqxPub);
      final eqxAddress = encodeNetworkPrefixedBase58Check(
        prefix: netConfig.addressPrefix,
        versionByte: netConfig.addressVersionByte,
        hash20: eqxHash,
      );
      final standardEqxAddress = encodeNetworkPrefixedBase58Check(
        prefix: '',
        versionByte: 0x21,
        hash20: eqxHash,
      );

      // 2. Bitcoin (BTC): m/84'/0'/0'/0/0 (secp256k1 -> Bech32 Native SegWit bc1q...)
      final btcChild = rootSecp.derivePath(btcDerivationPath);
      final btcPriv = btcChild.privateKey;
      if (btcPriv == null || btcPriv.length != 32) {
        throw const CryptographicSelfTestException(
          'BTC',
          'Missing 32-byte BIP-84 private key.',
        );
      }
      final btcPub = btcChild.publicKey;
      final btcHash = hash160(btcPub);
      final bitcoinAddress = encodeSegwitAddress('bc', 0, btcHash);

      // 3. Ethereum & Arbitrum (ETH / ARB / USDT): m/44'/60'/0'/0/0 (secp256k1 -> Keccak-256 + EIP-55)
      final evmChild = rootSecp.derivePath(evmDerivationPath);
      final evmPrivBytes = evmChild.privateKey;
      if (evmPrivBytes == null || evmPrivBytes.length != 32) {
        throw const CryptographicSelfTestException(
          'ETH',
          'Missing 32-byte BIP-44 EVM private key.',
        );
      }
      final evmPriv = EthPrivateKey(evmPrivBytes);
      final evmAddress = evmPriv.address.hexEip55;

      // 4. Solana (SOL / USDT-SPL): m/44'/501'/0'/0' (SLIP-0010 Ed25519 -> 32-byte Base58)
      final solKey = deriveSlip0010Ed25519Path(solDerivationPath, masterSeed);
      final solPub = EquinoxEd25519.publicKeyFromSeed(solKey.key);
      final solanaAddress = base58Encode(solPub);

      // 5. TON (TON / USDT-TON): m/44'/607'/0' (SLIP-0010 Ed25519 -> Wallet v4R2 + CRC16 UQ...)
      final tonKey = deriveSlip0010Ed25519Path(tonDerivationPath, masterSeed);
      final tonPub = EquinoxEd25519.publicKeyFromSeed(tonKey.key);
      final tonAddress = deriveTonV4R2NonBounceableAddress(tonPub);

      final wallet = DerivedMultichainWallet(
        eqxAddress: eqxAddress,
        standardEqxAddress: standardEqxAddress,
        bitcoinAddress: bitcoinAddress,
        evmAddress: evmAddress,
        solanaAddress: solanaAddress,
        tonAddress: tonAddress,
        eqxPublicKey: Uint8List.fromList(eqxPub),
        bitcoinPublicKey: Uint8List.fromList(btcPub),
        evmPublicKey: Uint8List.fromList(evmChild.publicKey),
        solanaPublicKey: Uint8List.fromList(solPub),
        tonPublicKey: Uint8List.fromList(tonPub),
        chainId: netConfig.chainId,
        addressPrefix: netConfig.addressPrefix,
        selfTestPassed: true,
      );

      // Sign-Before-Display Cryptographic Self-Test for every chain
      try {
        _verifyEqxSelfTest(
          wallet.eqxAddress,
          wallet.standardEqxAddress,
          eqxKey.key,
          eqxPub,
          netConfig,
        );
        _verifyBitcoinSelfTest(wallet.bitcoinAddress, btcPriv, btcPub);
        _verifyEvmSelfTest(wallet.evmAddress, evmPrivBytes);
        _verifySolanaSelfTest(wallet.solanaAddress, solKey.key, solPub);
        _verifyTonSelfTest(wallet.tonAddress, tonKey.key, tonPub);
      } finally {
        _zeroize(eqxKey.key);
        _zeroize(eqxKey.chainCode);
        _zeroize(btcPriv);
        _zeroize(evmPrivBytes);
        _zeroize(solKey.key);
        _zeroize(solKey.chainCode);
        _zeroize(tonKey.key);
        _zeroize(tonKey.chainCode);
      }

      return wallet;
    } finally {
      _zeroize(masterSeed);
    }
  }

  /// Public Sign-Before-Display self-test entry point. Can be used to verify any
  /// derived address bundle against its mnemonic before showing deposit addresses.
  static void verifyBeforeDisplay({
    required String mnemonic,
    required DerivedMultichainWallet wallet,
    EquinoxNetworkConfig? networkConfig,
  }) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const CryptographicSelfTestException(
        'MNEMONIC',
        'Invalid 12-word BIP-39 recovery phrase.',
      );
    }
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final masterSeed = bip39.mnemonicToSeed(normalized);
    try {
      final rootSecp = bip32.BIP32.fromSeed(masterSeed);
      final eqxKey = deriveSlip0010Ed25519Path(eqxDerivationPath, masterSeed);
      final eqxPub = EquinoxEd25519.publicKeyFromSeed(eqxKey.key);
      final btcChild = rootSecp.derivePath(btcDerivationPath);
      final evmChild = rootSecp.derivePath(evmDerivationPath);
      final solKey = deriveSlip0010Ed25519Path(solDerivationPath, masterSeed);
      final solPub = EquinoxEd25519.publicKeyFromSeed(solKey.key);
      final tonKey = deriveSlip0010Ed25519Path(tonDerivationPath, masterSeed);
      final tonPub = EquinoxEd25519.publicKeyFromSeed(tonKey.key);
      try {
        _verifyEqxSelfTest(
          wallet.eqxAddress,
          wallet.standardEqxAddress,
          eqxKey.key,
          eqxPub,
          netConfig,
        );
        _verifyBitcoinSelfTest(
          wallet.bitcoinAddress,
          btcChild.privateKey!,
          btcChild.publicKey,
        );
        _verifyEvmSelfTest(wallet.evmAddress, evmChild.privateKey!);
        _verifySolanaSelfTest(wallet.solanaAddress, solKey.key, solPub);
        _verifyTonSelfTest(wallet.tonAddress, tonKey.key, tonPub);
      } finally {
        _zeroize(eqxKey.key);
        _zeroize(eqxKey.chainCode);
        if (btcChild.privateKey != null) _zeroize(btcChild.privateKey!);
        if (evmChild.privateKey != null) _zeroize(evmChild.privateKey!);
        _zeroize(solKey.key);
        _zeroize(solKey.chainCode);
        _zeroize(tonKey.key);
        _zeroize(tonKey.chainCode);
      }
    } finally {
      _zeroize(masterSeed);
    }
  }

  /// Derives the Equinox Ed25519 signing keypair (`m/44'/9333'/0'/0'`) and verifies
  /// its address checksum and signature capability before returning.
  static ({String address, Uint8List publicKey, Uint8List seed32})
      deriveEqxSigningKeyPair(
    String mnemonic, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }
    final netConfig = networkConfig ?? NetworkController.instance.config;
    final masterSeed = bip39.mnemonicToSeed(normalized);
    try {
      final eqxKey = deriveSlip0010Ed25519Path(eqxDerivationPath, masterSeed);
      final eqxPub = EquinoxEd25519.publicKeyFromSeed(eqxKey.key);
      final eqxHash = hash160(eqxPub);
      final eqxAddr = encodeNetworkPrefixedBase58Check(
        prefix: netConfig.addressPrefix,
        versionByte: netConfig.addressVersionByte,
        hash20: eqxHash,
      );
      final stdAddr = encodeNetworkPrefixedBase58Check(
        prefix: '',
        versionByte: 0x21,
        hash20: eqxHash,
      );
      _verifyEqxSelfTest(eqxAddr, stdAddr, eqxKey.key, eqxPub, netConfig);
      return (
        address: eqxAddr,
        publicKey: eqxPub,
        seed32: Uint8List.fromList(eqxKey.key),
      );
    } finally {
      _zeroize(masterSeed);
    }
  }

  /// Derives the BIP-44 EVM private key (`m/44'/60'/0'/0/0`) and validates its EIP-55 self-test.
  static EthPrivateKey deriveVerifiedEvmPrivateKey(String mnemonic) {
    final normalized = normalizeMnemonic(mnemonic);
    if (!isValidMnemonic(normalized)) {
      throw const FormatException('Invalid 12-word BIP-39 recovery phrase');
    }
    final masterSeed = bip39.mnemonicToSeed(normalized);
    try {
      final evmChild = bip32.BIP32.fromSeed(masterSeed).derivePath(evmDerivationPath);
      final privBytes = evmChild.privateKey;
      if (privBytes == null || privBytes.length != 32) {
        throw const CryptographicSelfTestException(
          'ETH',
          'Missing 32-byte BIP-44 EVM private key.',
        );
      }
      final privKey = EthPrivateKey(Uint8List.fromList(privBytes));
      _verifyEvmSelfTest(privKey.address.hexEip55, privBytes);
      _zeroize(privBytes);
      return privKey;
    } finally {
      _zeroize(masterSeed);
    }
  }

  // ---------------------------------------------------------------------------
  // Sign-Before-Display Self-Test Routines
  // ---------------------------------------------------------------------------

  static List<int> _selfTestMessage(String chain, String address) =>
      utf8.encode('EQUINOX_SIGN_BEFORE_DISPLAY_V1|$chain|$address');

  static void _verifyEqxSelfTest(
    String eqxAddress,
    String standardEqxAddress,
    Uint8List seed32,
    Uint8List pubKey32,
    EquinoxNetworkConfig netConfig,
  ) {
    if (!isValidEqxAddress(eqxAddress, networkConfig: netConfig)) {
      throw const CryptographicSelfTestException(
        'EQX',
        'Equinox address failed Base58Check checksum verification.',
      );
    }
    if (!isValidEqxAddress(standardEqxAddress)) {
      throw const CryptographicSelfTestException(
        'EQX',
        'Standard Equinox address failed Base58Check checksum verification.',
      );
    }
    final expectedHash = hash160(pubKey32);
    final decodedHash = decodeEquinoxAddressHash160(
      eqxAddress,
      networkConfig: netConfig,
    );
    if (!_bytesEqual(expectedHash, decodedHash)) {
      throw const CryptographicSelfTestException(
        'EQX',
        'Equinox address Hash160 does not match derived Ed25519 public key.',
      );
    }
    final msg = _selfTestMessage('EQX', eqxAddress);
    final sig = EquinoxEd25519.sign(seed32, msg);
    if (!EquinoxEd25519.verify(pubKey32, msg, sig)) {
      throw const CryptographicSelfTestException(
        'EQX',
        'Ed25519 sign-and-verify self-test failed.',
      );
    }
  }

  static void _verifyBitcoinSelfTest(
    String btcAddress,
    Uint8List privKey32,
    Uint8List compressedPubKey33,
  ) {
    if (!isValidBitcoinBech32Address(btcAddress, expectedHrp: 'bc')) {
      throw const CryptographicSelfTestException(
        'BTC',
        'Bitcoin Bech32 Native SegWit address failed checksum verification.',
      );
    }
    final decodedProgram = decodeSegwitAddress('bc', btcAddress);
    final expectedHash = hash160(compressedPubKey33);
    if (decodedProgram.witnessVersion != 0 ||
        !_bytesEqual(decodedProgram.program, expectedHash)) {
      throw const CryptographicSelfTestException(
        'BTC',
        'Bitcoin witness program does not match compressed secp256k1 public key.',
      );
    }

    final d = bytesToUnsignedInt(privKey32);
    final expectedPoint = (_secp256k1.G * d)!;
    final actualPoint = _secp256k1.curve.decodePoint(compressedPubKey33);
    if (actualPoint == null || actualPoint != expectedPoint) {
      throw const CryptographicSelfTestException(
        'BTC',
        'Bitcoin compressed public key does not match private key.',
      );
    }

    final digest = Uint8List.fromList(
      sha256.convert(_selfTestMessage('BTC', btcAddress)).bytes,
    );
    final signer = ECDSASigner(null, HMac(SHA256Digest(), 64));
    signer.init(true, PrivateKeyParameter(ECPrivateKey(d, _secp256k1)));
    final sig = signer.generateSignature(digest) as ECSignature;

    final verifier = ECDSASigner(null, HMac(SHA256Digest(), 64));
    verifier.init(false, PublicKeyParameter(ECPublicKey(actualPoint, _secp256k1)));
    if (!verifier.verifySignature(digest, sig)) {
      throw const CryptographicSelfTestException(
        'BTC',
        'secp256k1 ECDSA sign-and-verify self-test failed.',
      );
    }
  }

  static void _verifyEvmSelfTest(String evmAddress, Uint8List privKey32) {
    if (!isValidEip55Address(evmAddress)) {
      throw const CryptographicSelfTestException(
        'ETH',
        'EVM address failed EIP-55 mixed-case checksum verification.',
      );
    }
    final ethKey = EthPrivateKey(privKey32);
    if (ethKey.address.hexEip55 != evmAddress) {
      throw const CryptographicSelfTestException(
        'ETH',
        'EVM address does not match derived secp256k1 private key.',
      );
    }

    final msg = Uint8List.fromList(_selfTestMessage('ETH', evmAddress));
    final sigBytes = ethKey.signPersonalMessageToUint8List(msg);
    if (sigBytes.length != 65) {
      throw const CryptographicSelfTestException(
        'ETH',
        'Unexpected secp256k1 personal-sign signature length.',
      );
    }

    final prefix = utf8.encode('\x19Ethereum Signed Message:\n${msg.length}');
    final personalDigest = keccak256(Uint8List.fromList([...prefix, ...msg]));
    final msgSig = MsgSignature(
      bytesToUnsignedInt(sigBytes.sublist(0, 32)),
      bytesToUnsignedInt(sigBytes.sublist(32, 64)),
      sigBytes[64],
    );
    final expectedPub64 = privateKeyBytesToPublic(privKey32);
    final rawRecoveredPub = ecRecover(personalDigest, msgSig);
    final recoveredPub64 = _padBytesLeft(rawRecoveredPub, 64);
    if (!_bytesEqual(recoveredPub64, expectedPub64)) {
      throw const CryptographicSelfTestException(
        'ETH',
        'secp256k1 signature recovery self-test failed.',
      );
    }
    final recoveredAddr =
        EthereumAddress(publicKeyToAddress(recoveredPub64)).hexEip55;
    if (recoveredAddr != evmAddress) {
      throw const CryptographicSelfTestException(
        'ETH',
        'Recovered EIP-55 address mismatch during self-test.',
      );
    }
  }

  static void _verifySolanaSelfTest(
    String solAddress,
    Uint8List seed32,
    Uint8List pubKey32,
  ) {
    if (!isValidSolanaAddress(solAddress)) {
      throw const CryptographicSelfTestException(
        'SOL',
        'Solana address failed 32-byte Base58 validation.',
      );
    }
    final decoded = base58Decode(solAddress);
    if (!_bytesEqual(decoded, pubKey32)) {
      throw const CryptographicSelfTestException(
        'SOL',
        'Solana address bytes do not match derived Ed25519 public key.',
      );
    }
    final msg = _selfTestMessage('SOL', solAddress);
    final sig = EquinoxEd25519.sign(seed32, msg);
    if (!EquinoxEd25519.verify(pubKey32, msg, sig)) {
      throw const CryptographicSelfTestException(
        'SOL',
        'Ed25519 sign-and-verify self-test failed.',
      );
    }
  }

  static void _verifyTonSelfTest(
    String tonAddress,
    Uint8List seed32,
    Uint8List pubKey32,
  ) {
    if (!isValidTonAddress(tonAddress)) {
      throw const CryptographicSelfTestException(
        'TON',
        'TON address failed CRC16-CCITT checksum verification.',
      );
    }
    final expectedAddr = deriveTonV4R2NonBounceableAddress(pubKey32);
    if (tonAddress != expectedAddr) {
      throw const CryptographicSelfTestException(
        'TON',
        'TON Wallet v4R2 StateInit address does not match derived Ed25519 public key.',
      );
    }
    final msg = _selfTestMessage('TON', tonAddress);
    final sig = EquinoxEd25519.sign(seed32, msg);
    if (!EquinoxEd25519.verify(pubKey32, msg, sig)) {
      throw const CryptographicSelfTestException(
        'TON',
        'Ed25519 sign-and-verify self-test failed.',
      );
    }
  }

  // ---------------------------------------------------------------------------
  // SLIP-0010 Ed25519 Key Derivation
  // ---------------------------------------------------------------------------

  static ({Uint8List key, Uint8List chainCode}) deriveSlip0010Ed25519Path(
    String path,
    Uint8List seedBytes,
  ) {
    if (!RegExp(r"^m(\/\d+')+$").hasMatch(path)) {
      throw ArgumentError.value(
        path,
        'path',
        'SLIP-0010 Ed25519 requires all path segments to be hardened.',
      );
    }
    final masterMac =
        Hmac(sha512, utf8.encode('ed25519 seed')).convert(seedBytes).bytes;
    var key = Uint8List.fromList(masterMac.sublist(0, 32));
    var chainCode = Uint8List.fromList(masterMac.sublist(32, 64));

    final segments = path.split('/').sublist(1);
    for (final segment in segments) {
      final rawIndex = int.parse(segment.substring(0, segment.length - 1));
      final index = rawIndex | _hardenedOffset;
      final data = Uint8List(37);
      data[0] = 0x00;
      data.setRange(1, 33, key);
      data.buffer.asByteData().setUint32(33, index);

      final childMac = Hmac(sha512, chainCode).convert(data).bytes;
      _zeroize(data);
      _zeroize(key);
      _zeroize(chainCode);
      key = Uint8List.fromList(childMac.sublist(0, 32));
      chainCode = Uint8List.fromList(childMac.sublist(32, 64));
    }
    return (key: key, chainCode: chainCode);
  }

  // ---------------------------------------------------------------------------
  // TON Wallet v4R2 StateInit + CRC16-CCITT Checksum
  // ---------------------------------------------------------------------------

  /// Derives the TON Wallet v4R2 non-bounceable mainnet deposit address (`UQ...`)
  /// from a 32-byte Ed25519 public key using official TVM Cell StateInit hashing
  /// and CRC16-CCITT (XMODEM) checksum.
  static String deriveTonV4R2NonBounceableAddress(
    Uint8List publicKey32, {
    int workchain = 0,
    int walletId = _tonV4R2DefaultWalletId,
  }) {
    if (publicKey32.length != 32) {
      throw ArgumentError.value(
        publicKey32.length,
        'publicKey32',
        'TON public key must be 32 bytes.',
      );
    }

    // Wallet v4R2 initial data cell:
    // seqno:uint32(0) | subwallet_id:uint32(walletId) | public_key:bits256 | plugins:(Maybe ^Cell)=0
    // Total bits = 321 (40 full bytes + 1 bit '0' -> padded with completion tag '1' => 0x40).
    // Cell descriptor: d1 = 0 (0 refs), d2 = floor(321/8) + ceil(321/8) = 40 + 41 = 81 (0x51).
    final dataRep = BytesBuilder(copy: false)
      ..addByte(0x00)
      ..addByte(0x51)
      ..add(const [0x00, 0x00, 0x00, 0x00]) // seqno = 0
      ..addByte((walletId >> 24) & 0xff)
      ..addByte((walletId >> 16) & 0xff)
      ..addByte((walletId >> 8) & 0xff)
      ..addByte(walletId & 0xff)
      ..add(publicKey32)
      ..addByte(0x40); // plugins=0 bit + BoC bit padding completion tag
    final dataHash = sha256.convert(dataRep.toBytes()).bytes;

    // StateInit cell:
    // split_depth:0 (1b) | special:0 (1b) | code:1 (1b) | data:1 (1b) | library:0 (1b)
    // 5 bits = 0b00110 -> padded with completion tag 1 => 0b00110100 = 0x34.
    // d1 = 2 (2 refs: code, data), d2 = floor(5/8) + ceil(5/8) = 1.
    final codeHash = _hexToBytes(_tonV4R2CodeHashHex);
    final stateInitRep = BytesBuilder(copy: false)
      ..addByte(0x02)
      ..addByte(0x01)
      ..addByte(0x34)
      ..addByte((_tonV4R2CodeDepth >> 8) & 0xff)
      ..addByte(_tonV4R2CodeDepth & 0xff)
      ..addByte(0x00) // data depth high
      ..addByte(0x00) // data depth low
      ..add(codeHash)
      ..add(dataHash);
    final accountId = sha256.convert(stateInitRep.toBytes()).bytes;

    final payload34 = Uint8List(34);
    payload34[0] = _tonNonBounceableMainnetTag;
    payload34[1] = workchain & 0xff;
    payload34.setRange(2, 34, accountId);

    final crc = crc16Ccitt(payload34);
    final full36 = Uint8List(36)
      ..setRange(0, 34, payload34)
      ..[34] = (crc >> 8) & 0xff
      ..[35] = crc & 0xff;
    return base64Url.encode(full36);
  }

  /// CRC16-CCITT (XMODEM: polynomial 0x1021, initial value 0x0000).
  static int crc16Ccitt(List<int> data) {
    var crc = 0x0000;
    for (final byte in data) {
      crc ^= (byte & 0xff) << 8;
      for (var i = 0; i < 8; i++) {
        if ((crc & 0x8000) != 0) {
          crc = ((crc << 1) ^ 0x1021) & 0xffff;
        } else {
          crc = (crc << 1) & 0xffff;
        }
      }
    }
    return crc & 0xffff;
  }

  /// Validates a TON user-friendly address (`UQ...` or `EQ...`) including Base64URL
  /// decoding, 36-byte length, workchain 0, and CRC16-CCITT checksum.
  static bool isValidTonAddress(
    String address, {
    bool requireNonBounceableMainnet = true,
  }) {
    final trimmed = address.trim();
    if (trimmed.length != 48) return false;
    try {
      final raw = base64Url.decode(trimmed);
      if (raw.length != 36) return false;
      final tag = raw[0];
      if (requireNonBounceableMainnet) {
        if (tag != _tonNonBounceableMainnetTag || !trimmed.startsWith('UQ')) {
          return false;
        }
      } else if (tag != _tonNonBounceableMainnetTag &&
          tag != _tonBounceableMainnetTag) {
        return false;
      }
      if (raw[1] != 0x00) return false;
      final expectedCrc = crc16Ccitt(raw.sublist(0, 34));
      final actualCrc = ((raw[34] & 0xff) << 8) | (raw[35] & 0xff);
      return expectedCrc == actualCrc;
    } catch (_) {
      return false;
    }
  }

  // ---------------------------------------------------------------------------
  // EIP-55, Bech32, Base58, and Base58Check Helpers & Validators
  // ---------------------------------------------------------------------------

  static bool isValidEip55Address(String address) {
    final trimmed = address.trim();
    if (!RegExp(r'^0x[0-9a-fA-F]{40}$').hasMatch(trimmed)) {
      return false;
    }
    final lowerHex = trimmed.substring(2).toLowerCase();
    final hash = keccak256(Uint8List.fromList(utf8.encode(lowerHex)));
    final hashHex =
        hash.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
    final expected = StringBuffer('0x');
    for (var i = 0; i < 40; i++) {
      final ch = lowerHex[i];
      final nibble = int.parse(hashHex[i], radix: 16);
      expected.write(nibble >= 8 ? ch.toUpperCase() : ch);
    }
    return trimmed == expected.toString();
  }

  static bool isValidSolanaAddress(String address) {
    final trimmed = address.trim();
    if (trimmed.length < 32 || trimmed.length > 44) return false;
    try {
      final decoded = base58Decode(trimmed);
      return decoded.length == 32 && base58Encode(decoded) == trimmed;
    } catch (_) {
      return false;
    }
  }

  static bool isValidBitcoinBech32Address(
    String address, {
    String expectedHrp = 'bc',
  }) {
    try {
      final decoded = decodeSegwitAddress(expectedHrp, address);
      return decoded.witnessVersion == 0 && decoded.program.length == 20;
    } catch (_) {
      return false;
    }
  }

  static bool isValidEqxAddress(
    String address, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    try {
      decodeEquinoxAddressHash160(address, networkConfig: networkConfig);
      return true;
    } catch (_) {
      return false;
    }
  }

  static Uint8List hash160(List<int> publicKey) {
    return RIPEMD160Digest().process(
      Uint8List.fromList(sha256.convert(publicKey).bytes),
    );
  }

  static String encodeNetworkPrefixedBase58Check({
    required String prefix,
    required int versionByte,
    required List<int> hash20,
  }) {
    final payload = Uint8List.fromList([versionByte, ...hash20]);
    final first = sha256.convert(payload).bytes;
    final second = sha256.convert(first).bytes;
    final full = Uint8List.fromList([...payload, ...second.sublist(0, 4)]);
    return '$prefix${base58Encode(full)}';
  }

  static Uint8List decodeEquinoxAddressHash160(
    String address, {
    EquinoxNetworkConfig? networkConfig,
  }) {
    final trimmed = address.trim();

    final String encodedBody;
    final int expectedVersion;
    if (networkConfig != null) {
      final error = networkConfig.validateRecipientAddressError(trimmed);
      if (error != null) {
        throw FormatException(error);
      }
      if (trimmed.startsWith('teqx')) {
        encodedBody = trimmed.substring(4);
        expectedVersion = EquinoxNetworkConfig.testnet.addressVersionByte;
      } else if (trimmed.startsWith('eqx')) {
        encodedBody = trimmed.substring(3);
        expectedVersion = EquinoxNetworkConfig.mainnet.addressVersionByte;
      } else if (trimmed.startsWith('E')) {
        encodedBody = trimmed;
        expectedVersion = 0x21;
      } else {
        throw const FormatException('Invalid Equinox address prefix.');
      }
    } else {
      if (trimmed.startsWith('teqx')) {
        encodedBody = trimmed.substring(4);
        expectedVersion = EquinoxNetworkConfig.testnet.addressVersionByte;
      } else if (trimmed.startsWith('eqx')) {
        encodedBody = trimmed.substring(3);
        expectedVersion = EquinoxNetworkConfig.mainnet.addressVersionByte;
      } else if (trimmed.startsWith('E')) {
        encodedBody = trimmed;
        expectedVersion = 0x21;
      } else {
        throw const FormatException('Invalid Equinox address prefix.');
      }
    }

    final raw = base58Decode(encodedBody);
    if (raw.length != 25 || raw[0] != expectedVersion) {
      throw const FormatException(
        'Invalid Equinox address payload length or version byte.',
      );
    }
    final payload = raw.sublist(0, 21);
    final first = sha256.convert(payload).bytes;
    final second = sha256.convert(first).bytes;
    for (var i = 0; i < 4; i++) {
      if (raw[21 + i] != second[i]) {
        throw const FormatException('Equinox address checksum mismatch.');
      }
    }
    return Uint8List.fromList(raw.sublist(1, 21));
  }

  static String base58Encode(Uint8List bytes) {
    var intData = BigInt.zero;
    for (final b in bytes) {
      intData = (intData << 8) | BigInt.from(b);
    }
    final sb = StringBuffer();
    final base = BigInt.from(58);
    while (intData > BigInt.zero) {
      final rem = (intData % base).toInt();
      intData = intData ~/ base;
      sb.write(_base58Alphabet[rem]);
    }
    for (final b in bytes) {
      if (b == 0) {
        sb.write(_base58Alphabet[0]);
      } else {
        break;
      }
    }
    return sb.toString().split('').reversed.join();
  }

  static Uint8List base58Decode(String input) {
    if (input.isEmpty) {
      throw const FormatException('Empty Base58 input.');
    }
    var intData = BigInt.zero;
    final base = BigInt.from(58);
    for (var i = 0; i < input.length; i++) {
      final digit = _base58Alphabet.indexOf(input[i]);
      if (digit < 0) {
        throw FormatException('Invalid Base58 character: ${input[i]}');
      }
      intData = intData * base + BigInt.from(digit);
    }
    final decoded = <int>[];
    while (intData > BigInt.zero) {
      decoded.add((intData & BigInt.from(0xff)).toInt());
      intData >>= 8;
    }
    final bytes = decoded.reversed.toList();
    var leadingZeros = 0;
    while (leadingZeros < input.length && input[leadingZeros] == '1') {
      leadingZeros++;
    }
    return Uint8List.fromList([
      ...List<int>.filled(leadingZeros, 0),
      ...bytes,
    ]);
  }

  static String encodeSegwitAddress(
    String hrp,
    int witnessVersion,
    List<int> witnessProgram,
  ) {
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
    ].map((value) => _bech32Charset[value]).join()}';
  }

  static ({int witnessVersion, Uint8List program}) decodeSegwitAddress(
    String expectedHrp,
    String address,
  ) {
    final trimmed = address.trim();
    if (trimmed != trimmed.toLowerCase() && trimmed != trimmed.toUpperCase()) {
      throw const FormatException('Mixed-case Bech32 address is invalid.');
    }
    final lower = trimmed.toLowerCase();
    final sepIndex = lower.lastIndexOf('1');
    if (sepIndex < 1 || sepIndex + 7 > lower.length) {
      throw const FormatException('Invalid Bech32 separator position.');
    }
    final hrp = lower.substring(0, sepIndex);
    if (hrp != expectedHrp) {
      throw FormatException('Unexpected Bech32 HRP: $hrp');
    }
    final dataPart = lower.substring(sepIndex + 1);
    final decodedValues = <int>[];
    for (var i = 0; i < dataPart.length; i++) {
      final val = _bech32Charset.indexOf(dataPart[i]);
      if (val < 0) {
        throw FormatException('Invalid Bech32 character: ${dataPart[i]}');
      }
      decodedValues.add(val);
    }
    if (_bech32Polymod([..._expandHrp(hrp), ...decodedValues]) != 1) {
      throw const FormatException('Bech32 checksum mismatch.');
    }
    final payload5Bit = decodedValues.sublist(0, decodedValues.length - 6);
    if (payload5Bit.isEmpty) {
      throw const FormatException('Empty Bech32 witness payload.');
    }
    final witnessVersion = payload5Bit.first;
    if (witnessVersion != 0) {
      throw FormatException('Unsupported witness version: $witnessVersion');
    }
    final program = Uint8List.fromList(
      _convertBits(payload5Bit.sublist(1), 5, 8, false),
    );
    if (program.length != 20 && program.length != 32) {
      throw const FormatException('Invalid SegWit witness program length.');
    }
    return (witnessVersion: witnessVersion, program: program);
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

  static Uint8List _hexToBytes(String hex) {
    final clean = hex.trim();
    final out = Uint8List(clean.length ~/ 2);
    for (var i = 0; i < out.length; i++) {
      out[i] = int.parse(clean.substring(i * 2, i * 2 + 2), radix: 16);
    }
    return out;
  }

  static bool _bytesEqual(List<int> a, List<int> b) {
    if (a.length != b.length) return false;
    var diff = 0;
    for (var i = 0; i < a.length; i++) {
      diff |= a[i] ^ b[i];
    }
    return diff == 0;
  }

  static Uint8List _padBytesLeft(Uint8List bytes, int targetLength) {
    if (bytes.length == targetLength) return bytes;
    if (bytes.length > targetLength) {
      return Uint8List.fromList(bytes.sublist(bytes.length - targetLength));
    }
    final out = Uint8List(targetLength);
    out.setRange(targetLength - bytes.length, targetLength, bytes);
    return out;
  }

  static void _zeroize(Uint8List bytes) {
    bytes.fillRange(0, bytes.length, 0);
  }
}
