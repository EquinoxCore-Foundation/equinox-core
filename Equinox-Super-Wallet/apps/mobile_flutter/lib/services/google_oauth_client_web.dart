import 'dart:async';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';

import 'package:http/http.dart' as http;
import 'package:web/web.dart' as web;

import 'google_oauth_client_models.dart';

/// Reads optional `<meta name="google-signin-client_id" content="...">` on Web.
String readConfiguredGoogleWebClientId() {
  try {
    final meta = web.document.querySelector(
      'meta[name="google-signin-client_id"]',
    );
    return normalizeGoogleClientId(meta?.getAttribute('content'));
  } catch (error, stackTrace) {
    logGoogleAuth('web_meta_read_error', error, stackTrace);
    return '';
  }
}

/// Runs Google OAuth 2.0 in Chrome via `chrome.identity.launchWebAuthFlow`
/// (when running as a Chrome Extension with `identity` permission) or via a
/// standard browser OAuth popup window.
Future<GoogleOAuthProfile> performGoogleOAuthSignIn({
  required String clientId,
  String? clientSecret,
  http.Client? httpClient,
}) async {
  final trimmedClientId = normalizeGoogleClientId(clientId);
  if (trimmedClientId.isEmpty) {
    logGoogleAuth(
      'missing_web_client_id',
      'Pass --dart-define=GOOGLE_WEB_CLIENT_ID=<id>.apps.googleusercontent.com '
          'or set <meta name="google-signin-client_id"> in web/index.html.',
    );
    throw const FormatException(
      'GOOGLE_WEB_CLIENT_ID is not configured for Web (Chrome).',
    );
  }

  final pkce = GooglePkceParams.generate();
  final extensionIdentity = _chromeIdentityApi();
  if (extensionIdentity != null) {
    try {
      final redirectUri = _chromeRedirectUrl(extensionIdentity);
      final authUri = _buildGoogleWebAuthUri(
        clientId: trimmedClientId,
        redirectUri: redirectUri,
        state: pkce.state,
      );
      final details = <String, Object?>{
        'url': authUri.toString(),
        'interactive': true,
      }.jsify();
      final responseUrl = (await extensionIdentity
              .callMethodVarArgs<JSPromise<JSString?>>(
                'launchWebAuthFlow'.toJS,
                [details],
              )
              .toDart)
          ?.toDart;
      if (responseUrl == null || responseUrl.isEmpty) {
        throw StateError('Chrome identity flow returned an empty URL.');
      }
      final accessToken = parseGoogleImplicitTokenCallback(
        responseUrl,
        expectedState: pkce.state,
      );
      return await fetchGoogleUserInfo(accessToken, httpClient: httpClient);
    } catch (error, stackTrace) {
      logGoogleAuth('chrome_identity_error', error, stackTrace);
      rethrow;
    }
  }

  final redirectUri = _currentOriginRedirectUri();
  final authUri = _buildGoogleWebAuthUri(
    clientId: trimmedClientId,
    redirectUri: redirectUri,
    state: pkce.state,
  );

  final popup = web.window.open(
    authUri.toString(),
    'equinox_google_oauth',
    'width=520,height=640,menubar=no,toolbar=no,status=no',
  );
  if (popup == null) {
    logGoogleAuth(
      'popup_blocked',
      'Chrome blocked the Google OAuth popup for $redirectUri.',
    );
    throw StateError(
      'Popup blocked by browser. Allow popups for $redirectUri to sign in with Google.',
    );
  }

  final accessToken = await _pollPopupForToken(
    popup,
    expectedState: pkce.state,
  );
  return await fetchGoogleUserInfo(accessToken, httpClient: httpClient);
}

Uri _buildGoogleWebAuthUri({
  required String clientId,
  required String redirectUri,
  required String state,
}) {
  return Uri.https('accounts.google.com', '/o/oauth2/v2/auth', {
    'client_id': clientId,
    'redirect_uri': redirectUri,
    'response_type': 'token',
    'scope': 'openid email profile',
    'state': state,
    'prompt': 'select_account',
  });
}

String _currentOriginRedirectUri() {
  final origin = web.window.location.origin;
  final path = web.window.location.pathname;
  return '$origin$path';
}

Future<String> _pollPopupForToken(
  web.Window popup, {
  required String expectedState,
}) async {
  final completer = Completer<String>();
  final deadline = DateTime.now().add(const Duration(minutes: 5));

  final timer = Timer.periodic(const Duration(milliseconds: 250), (t) {
    if (completer.isCompleted) {
      t.cancel();
      return;
    }
    if (DateTime.now().isAfter(deadline)) {
      t.cancel();
      try {
        popup.close();
      } catch (_) {}
      logGoogleAuth('web_popup_timeout', 'Google OAuth popup timed out.');
      completer.completeError(TimeoutException('Google sign-in timed out.'));
      return;
    }
    if (popup.closed) {
      t.cancel();
      logGoogleAuth('web_popup_closed', 'User closed Google sign-in window.');
      completer.completeError(
        StateError('Google sign-in window was closed before completing.'),
      );
      return;
    }

    try {
      final href = popup.location.href;
      if (href.contains('access_token=') || href.contains('error=')) {
        t.cancel();
        try {
          popup.close();
        } catch (_) {}
        final token = parseGoogleImplicitTokenCallback(
          href,
          expectedState: expectedState,
        );
        completer.complete(token);
      }
    } catch (_) {
      // Cross-origin access throws while popup is still on accounts.google.com.
    }
  });

  try {
    return await completer.future;
  } finally {
    timer.cancel();
  }
}

JSObject? _chromeIdentityApi() {
  try {
    final chrome = globalContext['chrome'];
    if (chrome == null) return null;
    final identity = (chrome as JSObject)['identity'];
    return identity as JSObject?;
  } catch (_) {
    return null;
  }
}

String _chromeRedirectUrl(JSObject identity) {
  final result = identity.callMethod<JSString?>('getRedirectURL'.toJS);
  final url = result?.toDart ?? '';
  if (url.isEmpty) {
    throw StateError('chrome.identity.getRedirectURL() returned empty string.');
  }
  return url;
}
