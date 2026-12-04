import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:equinox_super_wallet/eqx_auth_screen.dart';
import 'package:equinox_super_wallet/main.dart';
import 'package:equinox_super_wallet/screens/rewards_screen.dart';
import 'package:equinox_super_wallet/screens/scam_shield_screen.dart';
import 'package:equinox_super_wallet/services/biometric_service.dart';
import 'package:equinox_super_wallet/services/social_auth_service.dart';
import 'package:equinox_super_wallet/widgets/scam_shield_confirm_dialog.dart';

void main() {
  test('biometric security preference is persisted and disabled actions pass',
      () async {
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>;
      if (call.method == 'read') {
        return storedValues[arguments['key']];
      }
      if (call.method == 'write') {
        storedValues[arguments['key'] as String] = arguments['value'] as String;
        return null;
      }
      throw MissingPluginException('Unexpected secure-storage method');
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
    });

    expect(await BiometricService.isEnabled(), isFalse);
    expect(
      await BiometricService.authenticateIfEnabled(
        reason: 'Authorize a test action.',
      ),
      isTrue,
    );
    await BiometricService.disable();
    expect(await BiometricService.isEnabled(), isFalse);
  });

  test('social auth does not simulate providers outside test mode', () async {
    const service = SocialAuthService(testMode: false);
    await expectLater(
      service.signInWithProvider(SocialAuthProvider.google),
      throwsA(isA<UnsupportedError>()),
    );
    await expectLater(
      service.requestPhoneOtp('+15551234567'),
      throwsA(isA<UnsupportedError>()),
    );
  });

  testWidgets('social provider buttons complete the test-mode onboarding',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 600));
    final authenticatedVaults = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: EqxAuthScreen(
          onAuthenticated: (vaultName, _) => authenticatedVaults.add(vaultName),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('or use self-custody recovery'), findsOneWidget);
    expect(find.text('Import 12-Word Seed'), findsOneWidget);
    expect(find.text('Create 12-Word Seed'), findsOneWidget);

    await tester.tap(find.text('Continue with Google'));
    await tester.pumpAndSettle();
    expect(authenticatedVaults, contains('Google Test Vault'));

    await tester.ensureVisible(find.text('Continue with Apple'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Continue with Apple'));
    await tester.pumpAndSettle();
    expect(authenticatedVaults, contains('Apple Test Vault'));
    expect(tester.takeException(), isNull);
  });

  testWidgets('phone test-mode flow verifies the demo OTP', (tester) async {
    final authenticatedVaults = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: EqxAuthScreen(
          onAuthenticated: (vaultName, _) => authenticatedVaults.add(vaultName),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Continue with Phone (OTP)'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Continue with Phone (OTP)'));
    await tester.pump(const Duration(milliseconds: 350));
    await tester.enterText(
      find.byKey(const ValueKey('social-phone-input')),
      '+15551234567',
    );
    await tester.tap(find.text('Send code'));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 200));

    expect(find.text('Test code: 123456'), findsOneWidget);
    await tester.enterText(
      find.byKey(const ValueKey('social-otp-input')),
      SocialAuthService.testOtp,
    );
    await tester.tap(find.text('Verify & Continue'));
    await tester.pumpAndSettle();
    expect(authenticatedVaults, contains('Phone Test Vault'));
  });

  testWidgets('invalid imported recovery phrases cannot authenticate',
      (tester) async {
    var authenticated = false;
    await tester.pumpWidget(
      MaterialApp(
        home: EqxAuthScreen(
          onAuthenticated: (_, __) => authenticated = true,
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Import 12-Word Seed'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey('wallet-recovery-phrase')),
      'horizon vertex zephyr nebula equinox quantum cipher sovereign '
      'ledger orbit velvet prism',
    );
    await tester.ensureVisible(find.text('Import Wallet'));
    await tester.tap(find.text('Import Wallet'));
    await tester.pumpAndSettle();

    expect(find.text('Invalid 12-word BIP-39 recovery phrase'), findsOneWidget);
    expect(authenticated, isFalse);
  });

  testWidgets('wallet shell has no layout overflow at popup and full-tab sizes',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final shell = MaterialApp(
      home: EquinoxCleanShell(
        vaultName: 'Main Vault',
        vaultAddress: '',
        onSignOut: () {},
      ),
    );

    await tester.binding.setSurfaceSize(const Size(400, 600));
    await tester.pumpWidget(shell);
    await tester.pump(const Duration(milliseconds: 100));
    final popupException = tester.takeException();
    expect(popupException, isNull, reason: '$popupException');

    await tester.binding.setSurfaceSize(const Size(1280, 900));
    await tester.pump();
    final fullTabException = tester.takeException();
    expect(fullTabException, isNull, reason: '$fullTabException');
  });

  testWidgets('transaction preview requires explicit confirmation',
      (tester) async {
    bool? confirmed;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Center(
            child: Builder(
              builder: (context) => ElevatedButton(
                onPressed: () async {
                  confirmed = await ScamShieldConfirmDialog.show(
                    context: context,
                    action: 'Send',
                    amount: '25.00 USDC',
                    counterparty: '0x1234...ABCD',
                    route: 'Equinox Wallet',
                  );
                },
                child: const Text('Preview'),
              ),
            ),
          ),
        ),
      ),
    );

    await tester.tap(find.text('Preview'));
    await tester.pumpAndSettle();
    expect(find.text('Contract not checked'), findsOneWidget);
    expect(find.textContaining('No contract registry or security check'),
        findsOneWidget);

    await tester.tap(find.text('Continue anyway'));
    await tester.pumpAndSettle();
    expect(confirmed, isTrue);
  });

  testWidgets('removing a sample updates only the local demo indicator',
      (tester) async {
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>;
      if (call.method == 'read') {
        return storedValues[arguments['key']];
      }
      if (call.method == 'write') {
        storedValues[arguments['key'] as String] = arguments['value'] as String;
        return null;
      }
      throw MissingPluginException('Unexpected secure-storage method');
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
    });

    await tester.pumpWidget(
      const MaterialApp(home: ScamShieldScreen()),
    );
    await tester.pumpAndSettle();
    expect(find.text('98'), findsOneWidget);

    await tester.tap(find.text('Remove Sample').first);
    await tester.pumpAndSettle();
    expect(find.text('100'), findsOneWidget);
    expect(find.text('No sample approvals'), findsOneWidget);
    expect(
      find.textContaining('not a wallet security assessment'),
      findsOneWidget,
    );
  });

  testWidgets('daily check-in persists and cannot be claimed twice',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 600));
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>;
      if (call.method == 'read') {
        return storedValues[arguments['key'] as String];
      }
      if (call.method == 'write') {
        storedValues[arguments['key'] as String] = arguments['value'] as String;
        return null;
      }
      throw MissingPluginException('Unexpected secure-storage method');
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
    });

    await tester.pumpWidget(const MaterialApp(home: RewardsScreen()));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    final claimButton = find.text('Claim Day 1 (+20)');
    await tester.ensureVisible(claimButton);
    await tester.pumpAndSettle();
    await tester.tap(claimButton);
    await tester.pumpAndSettle();

    expect(find.text('Claimed Today'), findsOneWidget);
    await tester.drag(find.byType(ListView).last, const Offset(0, 900));
    await tester.pumpAndSettle();
    expect(find.text('20 EQX Points'), findsOneWidget);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(const MaterialApp(home: RewardsScreen()));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('Claimed Today'));
    await tester.pumpAndSettle();
    expect(find.text('Claimed Today'), findsOneWidget);
    expect(find.text('Claim Day 1 (+20)'), findsNothing);
    await tester.drag(find.byType(ListView).last, const Offset(0, 900));
    await tester.pumpAndSettle();
    expect(find.text('20 EQX Points'), findsOneWidget);
  });

  testWidgets('lucky spin awards and persists one daily prize', (tester) async {
    const storageChannel =
        MethodChannel('plugins.it_nomads.com/flutter_secure_storage');
    final storedValues = <String, String>{};
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(storageChannel, (call) async {
      final arguments = call.arguments as Map<Object?, Object?>;
      if (call.method == 'read') {
        return storedValues[arguments['key'] as String];
      }
      if (call.method == 'write') {
        storedValues[arguments['key'] as String] = arguments['value'] as String;
        return null;
      }
      throw MissingPluginException('Unexpected secure-storage method');
    });
    addTearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(storageChannel, null);
    });

    await tester.pumpWidget(const MaterialApp(home: RewardsScreen()));
    await tester.pumpAndSettle();
    final spinButton = find.text('Spin for Points');
    await tester.ensureVisible(spinButton);
    await tester.pumpAndSettle();
    await tester.tap(spinButton);
    await tester.pumpAndSettle();

    expect(find.text('Lucky Spin!'), findsOneWidget);
    expect(find.textContaining('EQX Points'), findsWidgets);
    await tester.tap(find.text('Awesome'));
    await tester.pumpAndSettle();
    expect(find.text('Come Back Tomorrow'), findsOneWidget);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(const MaterialApp(home: RewardsScreen()));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('Come Back Tomorrow'));
    await tester.pumpAndSettle();
    expect(find.text('Come Back Tomorrow'), findsOneWidget);
    expect(
      storedValues['eqx_daily_rewards_state_v1'],
      contains('"lastSpinDate"'),
    );
  });
}
