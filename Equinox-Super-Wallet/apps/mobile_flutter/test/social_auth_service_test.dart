import 'package:flutter_test/flutter_test.dart';
import 'package:equinox_super_wallet/services/social_auth_service.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('debug provider sign-in returns an explicitly test-only result',
      () async {
    const service = SocialAuthService(testMode: true);

    final result = await service.signInWithProvider(SocialAuthProvider.google);

    expect(result.isTestMode, isTrue);
    expect(result.vaultName, 'Google Test Vault');
  });

  test('disabled social sign-in cannot return a test vault', () async {
    const service = SocialAuthService(testMode: false);

    await expectLater(
      service.signInWithProvider(SocialAuthProvider.apple),
      throwsA(isA<UnsupportedError>()),
    );
    expect(service.testMode, isFalse);
  });

  test('phone test flow rejects invalid numbers and codes', () async {
    const service = SocialAuthService(testMode: true);

    await expectLater(
      service.requestPhoneOtp('not-a-phone'),
      throwsA(isA<FormatException>()),
    );
    await expectLater(
      service.verifyPhoneOtp(phoneNumber: '+15551234567', otp: '000000'),
      throwsA(isA<FormatException>()),
    );
  });
}
