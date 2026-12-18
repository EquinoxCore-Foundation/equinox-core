import 'dart:async';

/// Platform-agnostic WebSocket transport abstraction for Windows, Android, and Web/Extension.
abstract class EquinoxWsTransport {
  Stream<String> get messages;
  Future<void> get done;
  bool get isClosed;

  void sendText(String payload);
  Future<void> close();
}

/// Thrown when platform WebSocket connections are bypassed under Flutter's
/// mocked test HTTP overrides (`TestWidgetsFlutterBinding`).
class WebSocketUnsupportedInTestException implements Exception {
  const WebSocketUnsupportedInTestException([
    this.message =
        'Platform WebSocket is unavailable under Flutter mock HttpOverrides.',
  ]);

  final String message;

  @override
  String toString() => 'WebSocketUnsupportedInTestException: $message';
}

/// Cooperative cancellation token for in-flight WebSocket connection attempts.
class EquinoxWsCancelToken {
  bool _cancelled = false;
  final List<void Function()> _listeners = <void Function()>[];

  bool get isCancelled => _cancelled;

  void addListener(void Function() onCancel) {
    if (_cancelled) {
      onCancel();
      return;
    }
    _listeners.add(onCancel);
  }

  void removeListener(void Function() onCancel) {
    _listeners.remove(onCancel);
  }

  void cancel() {
    if (_cancelled) return;
    _cancelled = true;
    final listeners = List<void Function()>.from(_listeners);
    _listeners.clear();
    for (final listener in listeners) {
      listener();
    }
  }
}

typedef EquinoxWsConnector = Future<EquinoxWsTransport> Function(
  Uri uri, {
  Duration connectTimeout,
});

typedef EquinoxWsCancellableConnector = Future<EquinoxWsTransport> Function(
  Uri uri, {
  Duration connectTimeout,
  EquinoxWsCancelToken? cancelToken,
});
