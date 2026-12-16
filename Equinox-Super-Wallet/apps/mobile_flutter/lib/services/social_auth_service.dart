import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;

import '../eqx_multichain_vault.dart';
import 'google_oauth_client.dart';

enum SocialAuthProvider { google, phone, apple }

class SocialAuthResult {
  const SocialAuthResult({
    required this.provider,
    required this.vaultName,
    required this.isTestMode,
    this.mnemonic,
    this.email,
  });

  final SocialAuthProvider provider;
  final String vaultName;
  final bool isTestMode;
  final String? mnemonic;
  final String? email;
}

typedef GoogleOAuthFlow = Future<GoogleOAuthProfile> Function(
  String clientId,
  http.Client? httpClient,
);

class SocialAuthService {
  const SocialAuthService({
    bool testMode = kDebugMode,
    this.googleClientIdOverride,
    this.googleWebClientIdOverride,
    this.googleOAuthFlow,
    this.httpClient,
  }) : _testMode = testMode;

  static const String testOtp = '123456';

  static const String googleClientId =
      String.fromEnvironment('GOOGLE_CLIENT_ID');

  static const String googleWebClientId =
      String.fromEnvironment('GOOGLE_WEB_CLIENT_ID');

  static const String googleClientSecret =
      String.fromEnvironment('GOOGLE_CLIENT_SECRET');

  // Optional Web3Auth fallback configuration for future MPC integration.
  static const String web3AuthClientId =
      String.fromEnvironment('WEB3AUTH_CLIENT_ID');

  final bool _testMode;
  final String? googleClientIdOverride;
  final String? googleWebClientIdOverride;
  final GoogleOAuthFlow? googleOAuthFlow;
  final http.Client? httpClient;

  bool get testMode => kDebugMode && _testMode;

  /// Resolves the Google Web (Chrome) Client ID from override,
  /// `--dart-define=GOOGLE_WEB_CLIENT_ID=...`, or `<meta name="google-signin-client_id">`.
  String get effectiveGoogleWebClientId {
    final overrideWeb = normalizeGoogleClientId(googleWebClientIdOverride);
    if (overrideWeb.isNotEmpty) return overrideWeb;
    final envWeb = normalizeGoogleClientId(googleWebClientId);
    if (envWeb.isNotEmpty) return envWeb;
    final metaWeb = normalizeGoogleClientId(readConfiguredGoogleWebClientId());
    if (metaWeb.isNotEmpty) return metaWeb;
    return '';
  }

  /// Resolves the active Google OAuth Client ID for the current platform.
  String get effectiveGoogleClientId {
    final overrideId = normalizeGoogleClientId(googleClientIdOverride);
    if (overrideId.isNotEmpty) return overrideId;
    if (kIsWeb) {
      final webId = effectiveGoogleWebClientId;
      if (webId.isNotEmpty) return webId;
      return normalizeGoogleClientId(googleClientId);
    }
    final nativeId = normalizeGoogleClientId(googleClientId);
    if (nativeId.isNotEmpty) return nativeId;
    return effectiveGoogleWebClientId;
  }

  bool get isGoogleConfigured => effectiveGoogleClientId.isNotEmpty;
  bool get isGoogleAvailable => testMode || isGoogleConfigured;

  Future<SocialAuthResult> signInWithProvider(
    SocialAuthProvider provider,
  ) async {
    if (provider == SocialAuthProvider.phone) {
      throw ArgumentError.value(provider, 'provider', 'Use phone OTP sign-in.');
    }
    if (provider == SocialAuthProvider.google && isGoogleConfigured) {
      try {
        final clientId = effectiveGoogleClientId;
        final flow = googleOAuthFlow ?? _defaultGoogleOAuthFlow;
        final profile = await flow(clientId, httpClient);
        final mnemonic = EqxMultiChainVault.deriveDeterministicMnemonic(
          'equinox-google-oauth-v1:${profile.subject}',
        );
        return SocialAuthResult(
          provider: SocialAuthProvider.google,
          vaultName: profile.vaultLabel,
          isTestMode: false,
          mnemonic: mnemonic,
          email: profile.email,
        );
      } on Object catch (error, stackTrace) {
        logGoogleAuth('provider_sign_in_error', error, stackTrace);
        rethrow;
      }
    }

    _requireTestMode(provider: provider);
    await Future<void>.delayed(const Duration(milliseconds: 350));
    return _testResult(provider);
  }

  static Future<GoogleOAuthProfile> _defaultGoogleOAuthFlow(
    String clientId,
    http.Client? httpClient,
  ) =>
      performGoogleOAuthSignIn(
        clientId: clientId,
        clientSecret: googleClientSecret,
        httpClient: httpClient,
      );

  Future<void> requestPhoneOtp(String phoneNumber) async {
    _requireTestMode(provider: SocialAuthProvider.phone);
    final normalizedPhone = phoneNumber.replaceAll(RegExp(r'[\s()-]'), '');
    if (!RegExp(r'^\+?[0-9]{7,15}$').hasMatch(normalizedPhone)) {
      throw const FormatException('Enter a valid phone number.');
    }

    await Future<void>.delayed(const Duration(milliseconds: 350));
  }

  Future<SocialAuthResult> verifyPhoneOtp({
    required String phoneNumber,
    required String otp,
  }) async {
    _requireTestMode(provider: SocialAuthProvider.phone);
    final normalizedPhone = phoneNumber.replaceAll(RegExp(r'[\s()-]'), '');
    if (!RegExp(r'^\+?[0-9]{7,15}$').hasMatch(normalizedPhone)) {
      throw const FormatException('Enter a valid phone number.');
    }
    if (otp.trim() != testOtp) {
      throw const FormatException('The test OTP is incorrect.');
    }

    await Future<void>.delayed(const Duration(milliseconds: 350));
    return _testResult(
      SocialAuthProvider.phone,
      subjectSuffix: normalizedPhone,
    );
  }

  void _requireTestMode({SocialAuthProvider? provider}) {
    if (!kDebugMode || !_testMode) {
      final configHint = kIsWeb
          ? 'Pass --dart-define=GOOGLE_WEB_CLIENT_ID=<id>.apps.googleusercontent.com '
              'or set <meta name="google-signin-client_id"> in web/index.html.'
          : 'Pass --dart-define=GOOGLE_CLIENT_ID=<id>.apps.googleusercontent.com '
              '(or GOOGLE_WEB_CLIENT_ID on Web).';
      logGoogleAuth(
        'not_configured',
        'Blocked ${provider?.name ?? 'social'} sign-in in non-test mode. $configHint',
      );
      throw UnsupportedError(
        'Social sign-in is not configured. $configHint',
      );
    }
  }

  SocialAuthResult _testResult(
    SocialAuthProvider provider, {
    String? subjectSuffix,
  }) {
    final name = switch (provider) {
      SocialAuthProvider.google => 'Google Test Vault',
      SocialAuthProvider.phone => 'Phone Test Vault',
      SocialAuthProvider.apple => 'Apple Test Vault',
    };
    final seedSuffix =
        subjectSuffix == null ? provider.name : '${provider.name}:$subjectSuffix';
    final mnemonic = EqxMultiChainVault.deriveDeterministicMnemonic(
      'equinox-social-test-v1:$seedSuffix',
    );
    return SocialAuthResult(
      provider: provider,
      vaultName: name,
      isTestMode: true,
      mnemonic: mnemonic,
    );
  }
}
