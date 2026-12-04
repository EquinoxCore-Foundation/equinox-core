import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:local_auth/local_auth.dart';

class BiometricService {
  BiometricService._();

  static const _enabledKey = 'eqx_biometric_lock_enabled_v1';
  static const _storage = FlutterSecureStorage(
    aOptions: AndroidOptions(encryptedSharedPreferences: true),
  );
  static final _localAuth = LocalAuthentication();

  static Future<bool> isEnabled() async =>
      await _storage.read(key: _enabledKey) == 'true';

  static Future<bool> enable() async {
    if (!await _localAuth.isDeviceSupported()) {
      throw StateError(
        'This device has no biometric or PIN/password authentication configured.',
      );
    }
    final authenticated = await authenticate(
      reason: 'Confirm your identity to enable wallet security.',
    );
    if (!authenticated) return false;
    await _storage.write(key: _enabledKey, value: 'true');
    return true;
  }

  static Future<void> disable() async {
    await _storage.write(key: _enabledKey, value: 'false');
  }

  static Future<bool> authenticateIfEnabled({
    required String reason,
  }) async {
    if (!await isEnabled()) return true;
    return authenticate(reason: reason);
  }

  static Future<bool> authenticate({required String reason}) async {
    if (!await _localAuth.isDeviceSupported()) {
      throw StateError(
        'Device authentication is unavailable. Configure biometrics or a device PIN/password.',
      );
    }
    return _localAuth.authenticate(
      localizedReason: reason,
      biometricOnly: false,
      persistAcrossBackgrounding: true,
    );
  }
}
