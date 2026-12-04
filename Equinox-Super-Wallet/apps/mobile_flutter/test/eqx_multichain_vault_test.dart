import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';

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
}
