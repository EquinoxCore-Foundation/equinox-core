import 'package:flutter/foundation.dart';

enum SocialAuthProvider { google, phone, apple }

class SocialAuthResult {
  const SocialAuthResult({
    required this.provider,
    required this.vaultName,
    required this.isTestMode,
  });

  final SocialAuthProvider provider;
  final String vaultName;
  final bool isTestMode;
}

class SocialAuthService {
  const SocialAuthService({bool testMode = kDebugMode}) : _testMode = testMode;

  static const String testOtp = '123456';

  // TODO: Insert Web3Auth Client ID.
  static const String web3AuthClientId =
      String.fromEnvironment('WEB3AUTH_CLIENT_ID');

  final bool _testMode;
  bool get testMode => kDebugMode && _testMode;

  Future<SocialAuthResult> signInWithProvider(
    SocialAuthProvider provider,
  ) async {
    if (provider == SocialAuthProvider.phone) {
      throw ArgumentError.value(provider, 'provider', 'Use phone OTP sign-in.');
    }
    _requireTestMode();
    await Future<void>.delayed(const Duration(milliseconds: 350));
    return _testResult(provider);
  }

  Future<void> requestPhoneOtp(String phoneNumber) async {
    _requireTestMode();
    final normalizedPhone = phoneNumber.replaceAll(RegExp(r'[\s()-]'), '');
    if (!RegExp(r'^\+?[0-9]{7,15}$').hasMatch(normalizedPhone)) {
      throw const FormatException('Enter a valid phone number.');
    }

    // TODO: Request an OTP through the configured Web3Auth/MPC provider.
    await Future<void>.delayed(const Duration(milliseconds: 350));
  }

  Future<SocialAuthResult> verifyPhoneOtp({
    required String phoneNumber,
    required String otp,
  }) async {
    _requireTestMode();
    final normalizedPhone = phoneNumber.replaceAll(RegExp(r'[\s()-]'), '');
    if (!RegExp(r'^\+?[0-9]{7,15}$').hasMatch(normalizedPhone)) {
      throw const FormatException('Enter a valid phone number.');
    }
    if (otp.trim() != testOtp) {
      throw const FormatException('The test OTP is incorrect.');
    }

    // TODO: Verify the OTP and create/restore an MPC wallet session.
    await Future<void>.delayed(const Duration(milliseconds: 350));
    return _testResult(SocialAuthProvider.phone);
  }

  void _requireTestMode() {
    if (!kDebugMode || !_testMode) {
      throw UnsupportedError(
        'Social sign-in is not configured. Add the Web3Auth Client ID and '
        'connect the MPC provider before enabling production authentication.',
      );
    }
  }

  SocialAuthResult _testResult(SocialAuthProvider provider) {
    final name = switch (provider) {
      SocialAuthProvider.google => 'Google Test Vault',
      SocialAuthProvider.phone => 'Phone Test Vault',
      SocialAuthProvider.apple => 'Apple Test Vault',
    };
    return SocialAuthResult(
      provider: provider,
      vaultName: name,
      isTestMode: true,
    );
  }
}
