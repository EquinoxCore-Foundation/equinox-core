import 'dart:convert';
import 'dart:math';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;

/// Verified profile returned by Google OAuth 2.0 userinfo endpoint.
class GoogleOAuthProfile {
  const GoogleOAuthProfile({
    required this.subject,
    this.email,
    this.displayName,
  });

  final String subject;
  final String? email;
  final String? displayName;

  String get vaultLabel {
    final trimmedName = displayName?.trim() ?? '';
    if (trimmedName.isNotEmpty) return '$trimmedName (Google)';
    final trimmedEmail = email?.trim() ?? '';
    if (trimmedEmail.isNotEmpty) return trimmedEmail;
    return 'Google Sovereign Vault';
  }
}

/// Generates PKCE verifier/challenge and CSRF state parameters.
class GooglePkceParams {
  const GooglePkceParams({
    required this.codeVerifier,
    required this.codeChallenge,
    required this.state,
  });

  final String codeVerifier;
  final String codeChallenge;
  final String state;

  factory GooglePkceParams.generate([Random? random]) {
    final rng = random ?? Random.secure();
    final verifierBytes = List<int>.generate(32, (_) => rng.nextInt(256));
    final stateBytes = List<int>.generate(16, (_) => rng.nextInt(256));
    final codeVerifier = _base64UrlNoPad(verifierBytes);
    final challengeDigest = sha256.convert(utf8.encode(codeVerifier)).bytes;
    return GooglePkceParams(
      codeVerifier: codeVerifier,
      codeChallenge: _base64UrlNoPad(challengeDigest),
      state: _base64UrlNoPad(stateBytes),
    );
  }

  static String _base64UrlNoPad(List<int> bytes) =>
      base64Url.encode(bytes).replaceAll('=', '');
}

/// Emits structured diagnostic logs for Google authentication failures.
void logGoogleAuth(
  String stage,
  Object message, [
  StackTrace? stackTrace,
]) {
  debugPrint('[EquinoxAuth][Google][$stage] $message');
  if (stackTrace != null && kDebugMode) {
    debugPrintStack(stackTrace: stackTrace, maxFrames: 6);
  }
}

/// Sanitizes optional Client ID strings by ignoring placeholder values.
String normalizeGoogleClientId(String? raw) {
  final trimmed = (raw ?? '').trim();
  if (trimmed.isEmpty) return '';
  final upper = trimmed.toUpperCase();
  if (upper.startsWith('YOUR_') ||
      upper.contains('REPLACE_ME') ||
      upper.contains('PLACEHOLDER')) {
    return '';
  }
  return trimmed;
}

/// Parses a `#access_token=...&state=...` OAuth callback URL and validates [expectedState].
String parseGoogleImplicitTokenCallback(
  String callbackUrl, {
  required String expectedState,
}) {
  final uri = Uri.tryParse(callbackUrl);
  if (uri == null) {
    throw const FormatException('Invalid OAuth callback URL.');
  }
  final params = <String, String>{
    ...uri.queryParameters,
    if (uri.fragment.isNotEmpty) ...Uri.splitQueryString(uri.fragment),
  };
  final err = params['error'];
  if (err != null && err.isNotEmpty) {
    final desc = params['error_description'];
    final detail = (desc != null && desc.isNotEmpty) ? '$err: $desc' : err;
    logGoogleAuth('oauth_callback_error', detail);
    throw StateError('Google sign-in denied ($detail).');
  }
  if (params['state'] != expectedState) {
    logGoogleAuth('oauth_state_mismatch', 'Received mismatched OAuth state.');
    throw const FormatException('Invalid OAuth callback state.');
  }
  final accessToken = params['access_token']?.trim() ?? '';
  if (accessToken.isEmpty) {
    throw const FormatException('Google OAuth callback missing access_token.');
  }
  return accessToken;
}

/// Fetches the verified OpenID profile for an OAuth [accessToken].
Future<GoogleOAuthProfile> fetchGoogleUserInfo(
  String accessToken, {
  http.Client? httpClient,
}) async {
  final client = httpClient ?? http.Client();
  final ownsClient = httpClient == null;
  try {
    final userResp = await client.get(
      Uri.https('openidconnect.googleapis.com', '/v1/userinfo'),
      headers: {'authorization': 'Bearer $accessToken'},
    );
    if (userResp.statusCode < 200 || userResp.statusCode >= 300) {
      logGoogleAuth(
        'userinfo_http_error',
        'HTTP ${userResp.statusCode}: ${userResp.body}',
      );
      throw StateError(
        'Failed to load Google user profile (HTTP ${userResp.statusCode}).',
      );
    }
    final userJson = jsonDecode(userResp.body);
    if (userJson is! Map) {
      throw const FormatException('Invalid profile payload from Google.');
    }
    final sub = userJson['sub']?.toString().trim() ?? '';
    if (sub.isEmpty) {
      throw const FormatException('Google profile missing subject ID.');
    }
    return GoogleOAuthProfile(
      subject: sub,
      email: userJson['email']?.toString(),
      displayName: userJson['name']?.toString(),
    );
  } finally {
    if (ownsClient) client.close();
  }
}
