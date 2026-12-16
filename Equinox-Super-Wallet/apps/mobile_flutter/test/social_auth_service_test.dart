import 'dart:convert';
import 'dart:io';

import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/main.dart';
import 'package:equinox_super_wallet/services/google_oauth_client_io.dart';
import 'package:equinox_super_wallet/services/google_oauth_client_models.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:equinox_super_wallet/services/social_auth_service.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  setUp(() {
    EqxMultiChainVault.lockVault();
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  tearDown(() {
    EqxMultiChainVault.lockVault();
  });

  test('debug provider sign-in returns an explicitly test-only result',
      () async {
    const service = SocialAuthService(testMode: true);

    final result = await service.signInWithProvider(SocialAuthProvider.google);

    expect(result.isTestMode, isTrue);
    expect(result.vaultName, 'Google Test Vault');
    expect(result.mnemonic, isNotNull);
    expect(EqxMultiChainVault.isValidMnemonic(result.mnemonic!), isTrue);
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

  test('configured Google OAuth works outside test mode and exchanges tokens',
      () async {
    final mockHttp = MockClient((req) async {
      if (req.url.host == 'oauth2.googleapis.com' &&
          req.url.path == '/token') {
        expect(req.bodyFields['code'], 'auth-code-123');
        expect(req.bodyFields['code_verifier'], 'verifier-abc');
        return http.Response(
          jsonEncode({'access_token': 'ya29.mock-token'}),
          200,
          headers: const {'content-type': 'application/json'},
        );
      }
      if (req.url.host == 'openidconnect.googleapis.com' &&
          req.url.path == '/v1/userinfo') {
        expect(req.headers['authorization'], 'Bearer ya29.mock-token');
        return http.Response(
          jsonEncode({
            'sub': 'google-uid-998877',
            'email': 'alice@equinox.org',
            'name': 'Alice Equinox',
          }),
          200,
          headers: const {'content-type': 'application/json'},
        );
      }
      return http.Response('Not found', 404);
    });

    final service = SocialAuthService(
      testMode: false,
      googleClientIdOverride: '12345.apps.googleusercontent.com',
      googleOAuthFlow: (clientId, _) => exchangeGoogleOAuthCode(
        clientId: clientId,
        code: 'auth-code-123',
        codeVerifier: 'verifier-abc',
        redirectUri: 'http://127.0.0.1:43210/callback',
        httpClient: mockHttp,
      ),
    );

    expect(service.isGoogleConfigured, isTrue);
    expect(service.isGoogleAvailable, isTrue);

    final result = await service.signInWithProvider(SocialAuthProvider.google);
    expect(result.isTestMode, isFalse);
    expect(result.vaultName, 'Alice Equinox (Google)');
    expect(result.email, 'alice@equinox.org');
    expect(result.mnemonic, isNotNull);
    expect(EqxMultiChainVault.isValidMnemonic(result.mnemonic!), isTrue);

    // Deterministic mnemonic for the same Google subject
    final repeat = await service.signInWithProvider(SocialAuthProvider.google);
    expect(repeat.mnemonic, result.mnemonic);
  });

  testWidgets(
      'EquinoxSuperWalletApp Google login unlocks vault and enters wallet',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 900));

    final mockOAuthService = SocialAuthService(
      testMode: false,
      googleClientIdOverride: '12345.apps.googleusercontent.com',
      googleOAuthFlow: (_, __) async => const GoogleOAuthProfile(
        subject: 'google-sub-42',
        email: 'dev@equinox.org',
        displayName: 'Dev User',
      ),
    );

    await tester.pumpWidget(
      EquinoxSuperWalletApp(socialAuthService: mockOAuthService),
    );
    await tester.pumpAndSettle();

    expect(EqxMultiChainVault.isUnlocked, isFalse);
    await tester.ensureVisible(find.text('Continue with Google'));
    await tester.tap(find.text('Continue with Google'));
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Vault is locked. Unlock with your password or create/import a seed vault.',
      ),
      findsNothing,
    );
    expect(EqxMultiChainVault.isUnlocked, isTrue);
    expect(find.text('Dev User (Google)'), findsOneWidget);
  });

  test('GOOGLE_WEB_CLIENT_ID resolution, placeholder guard, and Web OAuth callback parsing',
      () {
    expect(normalizeGoogleClientId(''), isEmpty);
    expect(normalizeGoogleClientId('YOUR_GOOGLE_WEB_CLIENT_ID'), isEmpty);
    expect(
      normalizeGoogleClientId('999888-web.apps.googleusercontent.com'),
      '999888-web.apps.googleusercontent.com',
    );

    const webService = SocialAuthService(
      testMode: false,
      googleWebClientIdOverride: '999888-web.apps.googleusercontent.com',
    );
    expect(
      webService.effectiveGoogleWebClientId,
      '999888-web.apps.googleusercontent.com',
    );
    expect(
      webService.effectiveGoogleClientId,
      '999888-web.apps.googleusercontent.com',
    );
    expect(webService.isGoogleConfigured, isTrue);
    expect(webService.isGoogleAvailable, isTrue);

    final token = parseGoogleImplicitTokenCallback(
      'https://wallet.equinox.app/#access_token=ya29.web-token&state=csrf123&token_type=Bearer',
      expectedState: 'csrf123',
    );
    expect(token, 'ya29.web-token');

    expect(
      () => parseGoogleImplicitTokenCallback(
        'https://wallet.equinox.app/#error=access_denied&error_description=User%20cancelled&state=csrf123',
        expectedState: 'csrf123',
      ),
      throwsStateError,
    );
    expect(
      () => parseGoogleImplicitTokenCallback(
        'https://wallet.equinox.app/#access_token=ya29.abc&state=wrong-state',
        expectedState: 'csrf123',
      ),
      throwsFormatException,
    );
  });

  testWidgets('Google sign-in logs structured diagnostics and shows error banner on failure',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 900));

    final logs = <String>[];
    final previousDebugPrint = debugPrint;
    debugPrint = (String? message, {int? wrapWidth}) {
      if (message != null) logs.add(message);
    };

    try {
      final failingService = SocialAuthService(
        testMode: false,
        googleWebClientIdOverride: '999888-web.apps.googleusercontent.com',
        googleOAuthFlow: (_, __) async =>
            throw StateError('Popup blocked by browser.'),
      );

      await tester.pumpWidget(
        EquinoxSuperWalletApp(socialAuthService: failingService),
      );
      await tester.pumpAndSettle();

      await tester.ensureVisible(find.text('Continue with Google'));
      await tester.tap(find.text('Continue with Google'));
      await tester.pumpAndSettle();

      expect(EqxMultiChainVault.isUnlocked, isFalse);
      expect(
        find.text('Google sign-in failed: Popup blocked by browser.'),
        findsOneWidget,
      );
      expect(
        logs.any((entry) => entry.contains('[EquinoxAuth][Google]')),
        isTrue,
      );
    } finally {
      debugPrint = previousDebugPrint;
    }
  });

  test(
      'Windows/Desktop loopback OAuth ignores /favicon.ico and completes token exchange',
      () async {
    final mockHttp = MockClient((req) async {
      if (req.url.host == 'oauth2.googleapis.com' &&
          req.url.path == '/token') {
        expect(req.bodyFields['code'], 'loopback-code-777');
        expect(req.bodyFields['client_secret'], 'desktop-secret');
        expect(req.bodyFields['code_verifier'], isNotEmpty);
        return http.Response(
          jsonEncode({'access_token': 'ya29.loopback-token'}),
          200,
          headers: const {'content-type': 'application/json'},
        );
      }
      if (req.url.host == 'openidconnect.googleapis.com' &&
          req.url.path == '/v1/userinfo') {
        return http.Response(
          jsonEncode({
            'sub': 'win-desktop-sub-1',
            'email': 'win@equinox.org',
            'name': 'Windows User',
          }),
          200,
          headers: const {'content-type': 'application/json'},
        );
      }
      return http.Response('Not found', 404);
    });

    final profile = await performGoogleOAuthLoopbackSignIn(
      clientId: 'desktop-client.apps.googleusercontent.com',
      clientSecret: 'desktop-secret',
      httpClient: mockHttp,
      launchAuthUrl: (authUri) async {
        expect(authUri.host, 'accounts.google.com');
        expect(authUri.queryParameters['code_challenge_method'], 'S256');
        final redirect = Uri.parse(authUri.queryParameters['redirect_uri']!);
        final state = authUri.queryParameters['state']!;

        Future<String> sendLoopbackGet(String pathAndQuery) async {
          final socket = await Socket.connect(
            InternetAddress.loopbackIPv4,
            redirect.port,
          );
          socket.write(
            'GET $pathAndQuery HTTP/1.1\r\n'
            'Host: 127.0.0.1:${redirect.port}\r\n'
            'Connection: close\r\n\r\n',
          );
          await socket.flush();
          final response = await utf8.decodeStream(socket);
          await socket.close();
          return response;
        }

        // 1. Browser requests /favicon.ico on loopback port -> safely ignored (204).
        final favResp = await sendLoopbackGet('/favicon.ico');
        expect(favResp, contains('204'));

        // 2. Google redirects browser back to /callback?code=...&state=... -> 200.
        final cbResp = await sendLoopbackGet(
          '/callback?code=loopback-code-777&state=${Uri.encodeQueryComponent(state)}',
        );
        expect(cbResp, contains('200'));
        return true;
      },
    );

    expect(profile.subject, 'win-desktop-sub-1');
    expect(profile.email, 'win@equinox.org');
    expect(profile.vaultLabel, 'Windows User (Google)');
  });
}
