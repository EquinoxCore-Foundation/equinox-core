import 'dart:async';
import 'dart:io' as io;

import 'equinox_ws_transport.dart';

bool _isMockTestHttpOverridesActive() {
  final overrides = io.HttpOverrides.current;
  if (overrides == null) return false;
  final typeName = overrides.runtimeType.toString();
  return typeName.contains('Test') || typeName.contains('Mock');
}

class _IoEquinoxWsTransport implements EquinoxWsTransport {
  _IoEquinoxWsTransport(this._socket) {
    _sub = _socket.listen(
      (dynamic data) {
        if (_closed) return;
        if (data is String) {
          _messagesController.add(data);
        } else if (data is List<int>) {
          _messagesController.add(String.fromCharCodes(data));
        }
      },
      onError: (Object error, StackTrace stackTrace) {
        if (!_doneCompleter.isCompleted) {
          _doneCompleter.completeError(error, stackTrace);
        }
      },
      onDone: () {
        _closed = true;
        if (!_doneCompleter.isCompleted) {
          _doneCompleter.complete();
        }
        if (!_messagesController.isClosed) {
          unawaited(_messagesController.close());
        }
      },
      cancelOnError: true,
    );
  }

  final io.WebSocket _socket;
  final StreamController<String> _messagesController =
      StreamController<String>.broadcast();
  final Completer<void> _doneCompleter = Completer<void>();
  StreamSubscription<dynamic>? _sub;
  bool _closed = false;

  @override
  Stream<String> get messages => _messagesController.stream;

  @override
  Future<void> get done => _doneCompleter.future;

  @override
  bool get isClosed => _closed;

  @override
  void sendText(String payload) {
    if (_closed) return;
    _socket.add(payload);
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    await _sub?.cancel();
    _sub = null;
    try {
      await _socket.close(io.WebSocketStatus.normalClosure, 'client_closed');
    } catch (_) {}
    if (!_doneCompleter.isCompleted) {
      _doneCompleter.complete();
    }
    if (!_messagesController.isClosed) {
      await _messagesController.close();
    }
  }
}

Future<EquinoxWsTransport> connectPlatformWebSocket(
  Uri uri, {
  Duration connectTimeout = const Duration(seconds: 6),
  EquinoxWsCancelToken? cancelToken,
}) {
  if (cancelToken?.isCancelled ?? false) {
    return Future<EquinoxWsTransport>.error(
      StateError('WebSocket connection cancelled for $uri'),
    );
  }
  if (_isMockTestHttpOverridesActive()) {
    return Future<EquinoxWsTransport>.error(
      WebSocketUnsupportedInTestException(
        'Skipped WebSocket.connect($uri) under ${io.HttpOverrides.current.runtimeType}.',
      ),
    );
  }

  final completer = Completer<EquinoxWsTransport>();
  final httpClient = io.HttpClient();
  Timer? timeoutTimer;
  late final void Function() onCancel;

  void finishCleanup({required bool abortClient}) {
    timeoutTimer?.cancel();
    timeoutTimer = null;
    cancelToken?.removeListener(onCancel);
    try {
      httpClient.close(force: abortClient);
    } catch (_) {}
  }

  onCancel = () {
    if (completer.isCompleted) return;
    finishCleanup(abortClient: true);
    completer.completeError(
      StateError('WebSocket connection cancelled for $uri'),
    );
  };

  cancelToken?.addListener(onCancel);

  timeoutTimer = Timer(connectTimeout, () {
    if (completer.isCompleted) return;
    finishCleanup(abortClient: true);
    completer.completeError(
      TimeoutException('WebSocket connection timed out', connectTimeout),
    );
  });

  io.WebSocket.connect(uri.toString(), customClient: httpClient).then(
    (io.WebSocket socket) {
      if (completer.isCompleted || (cancelToken?.isCancelled ?? false)) {
        finishCleanup(abortClient: true);
        unawaited(
          socket
              .close(io.WebSocketStatus.normalClosure, 'cancelled')
              .catchError((Object _) {}),
        );
        if (!completer.isCompleted) {
          completer.completeError(
            StateError('WebSocket connection cancelled for $uri'),
          );
        }
        return;
      }
      finishCleanup(abortClient: false);
      socket.pingInterval = const Duration(seconds: 20);
      completer.complete(_IoEquinoxWsTransport(socket));
    },
    onError: (Object error, StackTrace stackTrace) {
      if (completer.isCompleted) return;
      finishCleanup(abortClient: true);
      completer.completeError(error, stackTrace);
    },
  );

  return completer.future;
}
