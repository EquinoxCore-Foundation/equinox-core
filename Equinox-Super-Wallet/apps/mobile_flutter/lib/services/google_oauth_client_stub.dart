import 'package:http/http.dart' as http;

import 'google_oauth_client_models.dart';

/// Reads `<meta name="google-signin-client_id">` on Web targets; empty elsewhere.
String readConfiguredGoogleWebClientId() => '';

/// Fallback OAuth handler for unsupported platforms.
Future<GoogleOAuthProfile> performGoogleOAuthSignIn({
  required String clientId,
  String? clientSecret,
  http.Client? httpClient,
}) {
  logGoogleAuth('unsupported_platform', 'No IO or Web OAuth runtime available.');
  throw UnsupportedError(
    'Interactive Google OAuth sign-in is unavailable on this runtime.',
  );
}
