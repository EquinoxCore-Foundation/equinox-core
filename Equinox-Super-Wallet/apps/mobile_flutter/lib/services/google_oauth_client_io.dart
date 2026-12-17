import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;
import 'package:url_launcher/url_launcher.dart';

import 'google_oauth_client_models.dart';

/// Callback used to open an authorization URI in the user's browser.
typedef OAuthUrlLauncher = Future<bool> Function(Uri authUri);

/// Web meta tag lookup is unused on native IO targets.
String readConfiguredGoogleWebClientId() => '';

/// Executes an OAuth 2.0 Authorization Code + PKCE flow via a loopback HTTP
/// redirect (`http://127.0.0.1:<port>/callback`) for Windows/Desktop/Mobile
/// without relying on native `google_sign_in` plugins.
Future<GoogleOAuthProfile> performGoogleOAuthSignIn({
  required String clientId,
  String? clientSecret,
  http.Client? httpClient,
}) =>
    performGoogleOAuthLoopbackSignIn(
      clientId: clientId,
      clientSecret: clientSecret,
      httpClient: httpClient,
    );

/// Testable IO loopback OAuth entrypoint accepting a custom [launchAuthUrl].
Future<GoogleOAuthProfile> performGoogleOAuthLoopbackSignIn({
  required String clientId,
  String? clientSecret,
  http.Client? httpClient,
  OAuthUrlLauncher? launchAuthUrl,
}) async {
  final trimmedClientId = normalizeGoogleClientId(clientId);
  if (trimmedClientId.isEmpty) {
    logGoogleAuth('missing_client_id', 'GOOGLE_CLIENT_ID is empty.');
    throw const FormatException(
      'GOOGLE_CLIENT_ID is required for native Google OAuth.',
    );
  }

  final pkce = GooglePkceParams.generate();
  final HttpServer server;
  try {
    server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  } on SocketException catch (error, stackTrace) {
    logGoogleAuth('loopback_bind_error', error, stackTrace);
    throw StateError(
      'Could not start local OAuth callback listener on 127.0.0.1: ${error.message}',
    );
  }

  final redirectUri = 'http://127.0.0.1:${server.port}/callback';

  try {
    final authUri = Uri.https('accounts.google.com', '/o/oauth2/v2/auth', {
      'client_id': trimmedClientId,
      'redirect_uri': redirectUri,
      'response_type': 'code',
      'scope': 'openid email profile',
      'code_challenge': pkce.codeChallenge,
      'code_challenge_method': 'S256',
      'state': pkce.state,
      'prompt': 'select_account',
    });

    final codeFuture = _awaitCallbackCode(server, expectedState: pkce.state);
    final launcher = launchAuthUrl ?? _launchExternalBrowserSafely;
    final launched = await launcher(authUri);
    if (!launched) {
      logGoogleAuth('launch_failed', 'Could not open $authUri');
      unawaited(codeFuture.catchError((_) => ''));
      throw StateError('Could not launch browser for Google sign-in.');
    }

    final code = await codeFuture;
    return await exchangeGoogleOAuthCode(
      clientId: trimmedClientId,
      clientSecret: clientSecret,
      code: code,
      codeVerifier: pkce.codeVerifier,
      redirectUri: redirectUri,
      httpClient: httpClient,
    );
  } finally {
    await server.close(force: true);
  }
}

Future<bool> _launchExternalBrowserSafely(Uri authUri) async {
  try {
    final launched = await launchUrl(
      authUri,
      mode: LaunchMode.externalApplication,
    );
    if (launched) return true;
  } on MissingPluginException catch (error, stackTrace) {
    logGoogleAuth('url_launcher_missing_plugin', error, stackTrace);
  } on PlatformException catch (error, stackTrace) {
    logGoogleAuth('url_launcher_platform_error', error, stackTrace);
  }

  // Safe Windows fallback using ShellExecute/rundll32 without shell interpolation.
  if (Platform.isWindows) {
    try {
      final result = await Process.run(
        'rundll32.exe',
        ['url.dll,FileProtocolHandler', authUri.toString()],
      );
      if (result.exitCode == 0) return true;
    } on Object catch (error, stackTrace) {
      logGoogleAuth('windows_browser_fallback_error', error, stackTrace);
    }
  }
  return false;
}

Future<String> _awaitCallbackCode(
  HttpServer server, {
  required String expectedState,
}) async {
  final completer = Completer<String>();
  late final StreamSubscription<HttpRequest> sub;
  sub = server.listen((request) async {
    // Ignore browser auxiliary requests such as /favicon.ico while waiting for /callback.
    if (request.uri.path != '/callback') {
      request.response.statusCode = HttpStatus.noContent;
      await request.response.close();
      return;
    }

    final qp = request.uri.queryParameters;
    final error = qp['error'];
    final code = qp['code'];
    final state = qp['state'];

    // Verify CSRF state parameter BEFORE processing error or code parameters.
    if (state != expectedState) {
      logGoogleAuth('oauth_state_mismatch', 'Invalid state parameter.');
      await _writeHtmlResponse(
        request,
        status: HttpStatus.badRequest,
        message: 'Invalid OAuth callback state. Please try again.',
      );
      if (!completer.isCompleted) {
        completer.completeError(
          const FormatException('Invalid OAuth callback state.'),
        );
      }
      return;
    }

    if (error != null && error.isNotEmpty) {
      logGoogleAuth('oauth_callback_error', error);
      await _writeHtmlResponse(
        request,
        status: HttpStatus.badRequest,
        message: 'Google sign-in was cancelled. You can close this tab.',
      );
      if (!completer.isCompleted) {
        completer.completeError(StateError('Google sign-in error: $error'));
      }
      return;
    }

    if (code == null || code.isEmpty) {
      logGoogleAuth('oauth_missing_code', 'Missing authorization code.');
      await _writeHtmlResponse(
        request,
        status: HttpStatus.badRequest,
        message: 'Missing OAuth authorization code. Please try again.',
      );
      if (!completer.isCompleted) {
        completer.completeError(
          const FormatException('Missing OAuth authorization code.'),
        );
      }
      return;
    }

    await _writeHtmlResponse(
      request,
      status: HttpStatus.ok,
      message: 'Signed in to Equinox Super Wallet. You may close this tab.',
    );
    if (!completer.isCompleted) {
      completer.complete(code);
    }
  });

  try {
    return await completer.future.timeout(
      const Duration(minutes: 5),
      onTimeout: () {
        logGoogleAuth('timeout', 'Timed out waiting for OAuth callback.');
        throw TimeoutException('Google sign-in timed out.');
      },
    );
  } finally {
    await sub.cancel();
  }
}

Future<void> _writeHtmlResponse(
  HttpRequest request, {
  required int status,
  required String message,
}) async {
  request.response.statusCode = status;
  request.response.headers.contentType = ContentType.html;
  final safeMessage = message
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;')
      .replaceAll("'", '&#39;');
  request.response.write(
    '<!doctype html><html><body style="font-family:sans-serif;background:#09090B;color:#fff;padding:32px">'
    '<h3>Equinox Super Wallet</h3><p>$safeMessage</p></body></html>',
  );
  await request.response.close();
}

/// Exchanges [code] for tokens and fetches the verified Google user profile.
Future<GoogleOAuthProfile> exchangeGoogleOAuthCode({
  required String clientId,
  String? clientSecret,
  required String code,
  required String codeVerifier,
  required String redirectUri,
  http.Client? httpClient,
}) async {
  final client = httpClient ?? http.Client();
  final ownsClient = httpClient == null;
  try {
    final trimmedSecret = (clientSecret ?? '').trim();
    final tokenResp = await client.post(
      Uri.https('oauth2.googleapis.com', '/token'),
      headers: const {'content-type': 'application/x-www-form-urlencoded'},
      body: {
        'client_id': clientId,
        if (trimmedSecret.isNotEmpty) 'client_secret': trimmedSecret,
        'code': code,
        'code_verifier': codeVerifier,
        'redirect_uri': redirectUri,
        'grant_type': 'authorization_code',
      },
    );
    if (tokenResp.statusCode < 200 || tokenResp.statusCode >= 300) {
      logGoogleAuth(
        'token_exchange_error',
        'HTTP ${tokenResp.statusCode}: ${tokenResp.body}',
      );
      throw StateError(
        'Google token exchange failed (HTTP ${tokenResp.statusCode}).',
      );
    }
    final tokenJson = jsonDecode(tokenResp.body);
    if (tokenJson is! Map) {
      throw const FormatException('Invalid token response from Google.');
    }
    final accessToken = tokenJson['access_token']?.toString() ?? '';
    if (accessToken.isEmpty) {
      logGoogleAuth('token_missing', 'No access_token in Google response.');
      throw const FormatException('Missing access token from Google.');
    }

    return await fetchGoogleUserInfo(accessToken, httpClient: client);
  } finally {
    if (ownsClient) client.close();
  }
}
