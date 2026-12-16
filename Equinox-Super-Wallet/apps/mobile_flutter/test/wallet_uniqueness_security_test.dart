import 'dart:convert';
import 'dart:math';

import 'package:bip39/bip39.dart' as bip39;
import 'package:ed25519_hd_key/ed25519_hd_key.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/services/eqx_ed25519.dart';
import 'package:equinox_super_wallet/services/multichain_wallet_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

class _FixedSequenceRandom implements Random {
  _FixedSequenceRandom(this._bytes);

  final List<int> _bytes;
  int _index = 0;

  @override
  int nextInt(int max) {
    final val = _bytes[_index % _bytes.length];
    _index++;
    return val % max;
  }

  @override
  double nextDouble() => 0.0;

  @override
  bool nextBool() => false;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const knownVectorMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  test('CSPRNG mnemonic generation supports full 0..255 byte range and rejects zero entropy', () {
    // Regression guard against bip39 package's nextInt(255) bug: 0xff bytes must work.
    final maxEntropyMnemonic = MultichainWalletService.generateNewMnemonic(
      secureRandom: _FixedSequenceRandom(List<int>.filled(16, 0xff)),
    );
    expect(maxEntropyMnemonic.split(' '), hasLength(12));
    expect(MultichainWalletService.isValidMnemonic(maxEntropyMnemonic), isTrue);
    expect(maxEntropyMnemonic, startsWith('zoo zoo zoo'));

    // All-zero CSPRNG output must fail loudly rather than producing a predictable seed.
    expect(
      () => MultichainWalletService.generateNewMnemonic(
        secureRandom: _FixedSequenceRandom(List<int>.filled(16, 0x00)),
      ),
      throwsA(isA<WalletEntropyException>()),
    );
  });

  test('secure storage failures throw WalletStorageException with zero fallback seeds', () async {
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    EqxMultiChainVault.lockVault();

    // 1. PlatformException on read/write must throw WalletStorageException.
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      throw PlatformException(code: 'KEYSTORE_FAILED', message: 'Hardware keystore locked');
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
      EqxMultiChainVault.lockVault();
    });

    await expectLater(
      EqxMultiChainVault.hasEncryptedVault(),
      throwsA(isA<WalletStorageException>()),
    );
    await expectLater(
      EqxMultiChainVault.createVault(
        mnemonic: knownVectorMnemonic,
        password: 'correct-horse-battery',
        replaceExisting: true,
      ),
      throwsA(isA<WalletStorageException>()),
    );
    expect(EqxMultiChainVault.isUnlocked, isFalse);

    await expectLater(
      EqxMultiChainVault.unlockVault('correct-horse-battery'),
      throwsA(isA<WalletStorageException>()),
    );
    expect(EqxMultiChainVault.isUnlocked, isFalse);

    // 2. Silent storage drop (write succeeds, read-back returns null) must throw.
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      if (call.method == 'read') return null;
      if (call.method == 'write') return null;
      if (call.method == 'delete') return null;
      return null;
    });

    await expectLater(
      EqxMultiChainVault.createVault(
        mnemonic: knownVectorMnemonic,
        password: 'correct-horse-battery',
      ),
      throwsA(isA<WalletStorageException>()),
    );
    expect(EqxMultiChainVault.isUnlocked, isFalse);
  });

  test('derives authentic multi-chain addresses and passes Sign-Before-Display checks', () async {
    final wallet = MultichainWalletService.deriveVerifiedWallet(
      knownVectorMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );

    expect(wallet.selfTestPassed, isTrue);
    expect(wallet.bitcoinAddress, 'bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu');
    expect(wallet.evmAddress, '0x9858EfFD232B4033E47d90003D41EC34EcaEda94');
    expect(wallet.arbitrumAddress, wallet.evmAddress);
    expect(wallet.ethereumAddress, wallet.evmAddress);
    expect(wallet.tonAddress, startsWith('UQ'));
    expect(wallet.tonAddress, hasLength(48));
    expect(MultichainWalletService.isValidTonAddress(wallet.tonAddress), isTrue);
    expect(MultichainWalletService.isValidBitcoinBech32Address(wallet.bitcoinAddress), isTrue);
    expect(MultichainWalletService.isValidEip55Address(wallet.evmAddress), isTrue);
    expect(MultichainWalletService.isValidSolanaAddress(wallet.solanaAddress), isTrue);
    expect(
      MultichainWalletService.isValidEqxAddress(
        wallet.eqxAddress,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      isTrue,
    );

    // Cross-check SLIP-0010 against ed25519_hd_key reference implementation.
    final seed = bip39.mnemonicToSeed(knownVectorMnemonic);
    final solRef = await ED25519_HD_KEY.derivePath("m/44'/501'/0'/0'", seed);
    final solRefPub = Uint8List.fromList(
      await ED25519_HD_KEY.getPublicKey(solRef.key, false),
    );
    expect(
      wallet.solanaAddress,
      MultichainWalletService.base58Encode(solRefPub),
    );
  });

  test('Sign-Before-Display blocks display if any chain checksum or key binding is tampered', () {
    final wallet = MultichainWalletService.deriveVerifiedWallet(
      knownVectorMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final otherMnemonic = MultichainWalletService.generateNewMnemonic();
    final otherWallet = MultichainWalletService.deriveVerifiedWallet(
      otherMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );

    // Valid bundle passes.
    expect(
      () => MultichainWalletService.verifyBeforeDisplay(
        mnemonic: knownVectorMnemonic,
        wallet: wallet,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      returnsNormally,
    );

    // Tampered EVM checksum (lowercased EIP-55) is blocked.
    final badEvm = DerivedMultichainWallet(
      eqxAddress: wallet.eqxAddress,
      standardEqxAddress: wallet.standardEqxAddress,
      bitcoinAddress: wallet.bitcoinAddress,
      evmAddress: wallet.evmAddress.toLowerCase(),
      solanaAddress: wallet.solanaAddress,
      tonAddress: wallet.tonAddress,
      chainId: wallet.chainId,
      addressPrefix: wallet.addressPrefix,
      selfTestPassed: true,
    );
    expect(
      () => MultichainWalletService.verifyBeforeDisplay(
        mnemonic: knownVectorMnemonic,
        wallet: badEvm,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      throwsA(isA<CryptographicSelfTestException>()),
    );

    // Substituted valid BTC address from another wallet is blocked.
    final swappedBtc = DerivedMultichainWallet(
      eqxAddress: wallet.eqxAddress,
      standardEqxAddress: wallet.standardEqxAddress,
      bitcoinAddress: otherWallet.bitcoinAddress,
      evmAddress: wallet.evmAddress,
      solanaAddress: wallet.solanaAddress,
      tonAddress: wallet.tonAddress,
      chainId: wallet.chainId,
      addressPrefix: wallet.addressPrefix,
      selfTestPassed: true,
    );
    expect(
      () => MultichainWalletService.verifyBeforeDisplay(
        mnemonic: knownVectorMnemonic,
        wallet: swappedBtc,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      throwsA(isA<CryptographicSelfTestException>()),
    );

    // Substituted valid SOL address from another wallet is blocked.
    final swappedSol = DerivedMultichainWallet(
      eqxAddress: wallet.eqxAddress,
      standardEqxAddress: wallet.standardEqxAddress,
      bitcoinAddress: wallet.bitcoinAddress,
      evmAddress: wallet.evmAddress,
      solanaAddress: otherWallet.solanaAddress,
      tonAddress: wallet.tonAddress,
      chainId: wallet.chainId,
      addressPrefix: wallet.addressPrefix,
      selfTestPassed: true,
    );
    expect(
      () => MultichainWalletService.verifyBeforeDisplay(
        mnemonic: knownVectorMnemonic,
        wallet: swappedSol,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      throwsA(isA<CryptographicSelfTestException>()),
    );

    // Substituted valid TON address from another wallet is blocked.
    final swappedTon = DerivedMultichainWallet(
      eqxAddress: wallet.eqxAddress,
      standardEqxAddress: wallet.standardEqxAddress,
      bitcoinAddress: wallet.bitcoinAddress,
      evmAddress: wallet.evmAddress,
      solanaAddress: wallet.solanaAddress,
      tonAddress: otherWallet.tonAddress,
      chainId: wallet.chainId,
      addressPrefix: wallet.addressPrefix,
      selfTestPassed: true,
    );
    expect(
      () => MultichainWalletService.verifyBeforeDisplay(
        mnemonic: knownVectorMnemonic,
        wallet: swappedTon,
        networkConfig: EquinoxNetworkConfig.testnet,
      ),
      throwsA(isA<CryptographicSelfTestException>()),
    );

    // Corrupted TON CRC16 checksum is blocked.
    final badTonChar = wallet.tonAddress.endsWith('A') ? 'B' : 'A';
    final badTonChecksum =
        '${wallet.tonAddress.substring(0, wallet.tonAddress.length - 1)}$badTonChar';
    expect(MultichainWalletService.isValidTonAddress(badTonChecksum), isFalse);

    // Ed25519 verify rejects forged messages and signatures.
    final kp = MultichainWalletService.deriveEqxSigningKeyPair(
      knownVectorMnemonic,
      networkConfig: EquinoxNetworkConfig.testnet,
    );
    final msg = utf8.encode('test-message');
    final sig = EquinoxEd25519.sign(kp.seed32, msg);
    expect(EquinoxEd25519.verify(kp.publicKey, msg, sig), isTrue);
    expect(
      EquinoxEd25519.verify(kp.publicKey, utf8.encode('tampered'), sig),
      isFalse,
    );
    final forgedSig = Uint8List.fromList(sig)..[0] ^= 0x01;
    expect(EquinoxEd25519.verify(kp.publicKey, msg, forgedSig), isFalse);
  });

  test(
    '1,000 sequential wallets produce unique seeds and unique checksum-valid BTC/ETH/SOL/TON/EQX addresses',
    () {
      const walletCount = 1000;
      final mnemonics = <String>{};
      final btcAddresses = <String>{};
      final ethAddresses = <String>{};
      final solAddresses = <String>{};
      final tonAddresses = <String>{};
      final eqxAddresses = <String>{};
      final stdEqxAddresses = <String>{};

      for (var i = 0; i < walletCount; i++) {
        final mnemonic = MultichainWalletService.generateNewMnemonic();
        expect(
          MultichainWalletService.isValidMnemonic(mnemonic),
          isTrue,
          reason: 'Wallet #$i generated an invalid BIP-39 mnemonic',
        );
        expect(
          mnemonics.add(mnemonic),
          isTrue,
          reason: 'Duplicate mnemonic detected at index $i',
        );

        final wallet = MultichainWalletService.deriveVerifiedWallet(
          mnemonic,
          networkConfig: EquinoxNetworkConfig.mainnet,
        );
        expect(wallet.selfTestPassed, isTrue);

        // Per-wallet cross-chain distinctness.
        final perWalletAddresses = <String>{
          wallet.bitcoinAddress,
          wallet.evmAddress,
          wallet.solanaAddress,
          wallet.tonAddress,
          wallet.eqxAddress,
        };
        expect(
          perWalletAddresses,
          hasLength(5),
          reason: 'Wallet #$i collided addresses across different chains',
        );

        // Official format and checksum assertions for every chain.
        expect(wallet.bitcoinAddress, startsWith('bc1q'));
        expect(
          MultichainWalletService.isValidBitcoinBech32Address(
            wallet.bitcoinAddress,
          ),
          isTrue,
        );
        expect(wallet.evmAddress, startsWith('0x'));
        expect(
          MultichainWalletService.isValidEip55Address(wallet.evmAddress),
          isTrue,
        );
        expect(
          MultichainWalletService.isValidSolanaAddress(wallet.solanaAddress),
          isTrue,
        );
        expect(wallet.tonAddress, startsWith('UQ'));
        expect(
          MultichainWalletService.isValidTonAddress(wallet.tonAddress),
          isTrue,
        );
        expect(wallet.eqxAddress, startsWith('eqx'));
        expect(
          MultichainWalletService.isValidEqxAddress(
            wallet.eqxAddress,
            networkConfig: EquinoxNetworkConfig.mainnet,
          ),
          isTrue,
        );

        // Global non-collision across all 1,000 wallets.
        expect(
          btcAddresses.add(wallet.bitcoinAddress),
          isTrue,
          reason: 'Duplicate BTC address at index $i',
        );
        expect(
          ethAddresses.add(wallet.evmAddress),
          isTrue,
          reason: 'Duplicate ETH/ARB address at index $i',
        );
        expect(
          solAddresses.add(wallet.solanaAddress),
          isTrue,
          reason: 'Duplicate SOL address at index $i',
        );
        expect(
          tonAddresses.add(wallet.tonAddress),
          isTrue,
          reason: 'Duplicate TON address at index $i',
        );
        expect(
          eqxAddresses.add(wallet.eqxAddress),
          isTrue,
          reason: 'Duplicate EQX address at index $i',
        );
        expect(
          stdEqxAddresses.add(wallet.standardEqxAddress),
          isTrue,
          reason: 'Duplicate standard EQX address at index $i',
        );
      }

      expect(mnemonics, hasLength(walletCount));
      expect(btcAddresses, hasLength(walletCount));
      expect(ethAddresses, hasLength(walletCount));
      expect(solAddresses, hasLength(walletCount));
      expect(tonAddresses, hasLength(walletCount));
      expect(eqxAddresses, hasLength(walletCount));
      expect(stdEqxAddresses, hasLength(walletCount));
    },
    timeout: const Timeout(Duration(minutes: 10)),
  );
}
