import 'dart:convert';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';

@JS('JSON.parse')
external JSAny? _parseJson(JSString value);

@JS('JSON.stringify')
external JSString _stringifyJson(JSAny? value);

Future<JSAny?> _callPromise(
  JSObject target,
  String method,
  List<JSAny?> arguments,
) =>
    target
        .callMethodVarArgs<JSPromise<JSAny?>>(method.toJS, arguments)
        .toDart;

class DappWalletRequest {
  const DappWalletRequest({
    required this.id,
    required this.origin,
    required this.method,
    required this.params,
  });

  final String id;
  final String origin;
  final String method;
  final List<dynamic> params;
}

class DappRequestService {
  static const _pendingKey = 'equinoxPendingDappRequests';
  static const _activeChainKey = 'equinoxActiveEvmChainId';

  static Future<DappWalletRequest?> loadPendingRequest(
    String requestId,
  ) async {
    final chrome = _chromeRuntime;
    if (chrome == null) return null;
    final storage = chrome['storage'];
    if (storage == null) {
      throw StateError('The extension storage API is unavailable.');
    }
    final local = (storage as JSObject)['local'];
    if (local == null) {
      throw StateError('The extension local storage API is unavailable.');
    }
    final result = await _callPromise(
      local as JSObject,
      'get',
      [_pendingKey.toJS],
    );
    final data = jsonDecode(_stringifyJson(result).toDart);
    if (data is! Map) {
      throw const FormatException('Invalid extension storage response.');
    }
    final requests = data[_pendingKey];
    if (requests is! List) return null;
    for (final item in requests) {
      if (item is Map && item['id'] == requestId) {
        final params = item['params'];
        if (item['origin'] is! String ||
            item['method'] is! String ||
            params is! List) {
          throw const FormatException('Invalid pending dApp request.');
        }
        return DappWalletRequest(
          id: requestId,
          origin: item['origin'] as String,
          method: item['method'] as String,
          params: params,
        );
      }
    }
    return null;
  }

  static Future<void> respond({
    required String requestId,
    required bool approved,
    dynamic result,
    String? chainId,
    Map<String, dynamic>? error,
  }) async {
    final runtime = _chromeRuntime;
    if (runtime == null) {
      throw StateError('The Equinox extension runtime is unavailable.');
    }
    final message = <String, dynamic>{
      'type': 'equinox:dapp-approval',
      'requestId': requestId,
      'approved': approved,
      if (result != null || approved) 'result': result,
      if (chainId != null) 'chainId': chainId,
      if (error != null) 'error': error,
    };
    final responseValue = await _callPromise(
      runtime,
      'sendMessage',
      [_parseJson(jsonEncode(message).toJS)],
    );
    final response = jsonDecode(_stringifyJson(responseValue).toDart);
    if (response is! Map || response['ok'] != true) {
      final responseError = response is Map ? response['error'] : null;
      final description = responseError is Map
          ? responseError['message']
          : 'Unknown extension error.';
      throw StateError('Could not return dApp approval: $description');
    }
  }

  static Future<String?> loadActiveChain() async {
    final chrome = globalContext['chrome'];
    if (chrome == null) return null;
    final storage = (chrome as JSObject)['storage'];
    if (storage == null) return null;
    final local = (storage as JSObject)['local'];
    if (local == null) return null;
    final result = await _callPromise(
      local as JSObject,
      'get',
      [_activeChainKey.toJS],
    );
    final data = jsonDecode(_stringifyJson(result).toDart);
    if (data is Map && data[_activeChainKey] is String) {
      return (data[_activeChainKey] as String).toLowerCase();
    }
    return null;
  }

  static Future<void> syncActiveChain(String chainIdHex) async {
    final normalized = chainIdHex.trim().toLowerCase();
    final chrome = globalContext['chrome'];
    if (chrome == null) return;
    final storage = (chrome as JSObject)['storage'];
    if (storage != null) {
      final local = (storage as JSObject)['local'];
      if (local != null) {
        await _callPromise(
          local as JSObject,
          'set',
          [_parseJson(jsonEncode({_activeChainKey: normalized}).toJS)],
        );
      }
    }
    final runtime = _chromeRuntime;
    if (runtime != null) {
      await _callPromise(
        runtime,
        'sendMessage',
        [
          _parseJson(
            jsonEncode({
              'type': 'equinox:network-switched',
              'chainId': normalized,
            }).toJS,
          ),
        ],
      );
    }
  }

  static JSObject? get _chromeRuntime {
    final chrome = globalContext['chrome'];
    if (chrome == null) return null;
    final runtime = (chrome as JSObject)['runtime'];
    if (runtime == null) return null;
    return runtime as JSObject;
  }
}
