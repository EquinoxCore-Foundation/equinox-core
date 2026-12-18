import 'dart:async';
import 'dart:js_interop';

import 'package:web/web.dart' as web;

import 'equinox_ws_transport.dart';

class _WebEquinoxWsTransport implements EquinoxWsTransport {
  _WebEquinoxWsTransport._(this._socket);

  final web.WebSocket _socket;
  final StreamController<String> _messagesController =
      StreamController<String>.broadcast();
  final Completer<void> _doneCompleter = Completer<void>();
  final List<StreamSubscription<dynamic>> _subs = [];
  bool _closed = false;

  static Future<EquinoxWsTransport> connect(
    Uri uri, {
    Duration connectTimeout = const Duration(seconds: 6),
    EquinoxWsCancelToken? cancelToken,
  }) async {
    if (cancelToken?.isCancelled ?? false) {
      throw StateError('WebSocket connection cancelled for $uri');
    }

    final socket = web.WebSocket(uri.toString());
    final transport = _WebEquinoxWsTransport._(socket);
    final openCompleter = Completer<void>();

    late final StreamSubscription<web.Event> openSub;
    late final StreamSubscription<web.Event> earlyErrSub;
    late final StreamSubscription<web.CloseEvent> earlyCloseSub;
    late final Timer timeoutTimer;

    void onCancel() {
      if (!openCompleter.isCompleted) {
        openCompleter.completeError(
          StateError('WebSocket connection cancelled for $uri'),
        );
      }
    }

    cancelToken?.addListener(onCancel);
    timeoutTimer = Timer(connectTimeout, () {
      if (!openCompleter.isCompleted) {
        openCompleter.completeError(
          TimeoutException('WebSocket connection timed out', connectTimeout),
        );
      }
    });

    openSub = socket.onOpen.listen((_) {
      if (!openCompleter.isCompleted) {
        openCompleter.complete();
      }
    });
    earlyErrSub = socket.onError.listen((_) {
      if (!openCompleter.isCompleted) {
        openCompleter.completeError(
          StateError('WebSocket connection error for $uri'),
        );
      }
    });
    earlyCloseSub = socket.onClose.listen((web.CloseEvent ev) {
      if (!openCompleter.isCompleted) {
        openCompleter.completeError(
          StateError('WebSocket closed before open (code ${ev.code})'),
        );
      }
    });

    try {
      await openCompleter.future;
    } catch (e) {
      try {
        socket.close(1000, 'connect_timeout_or_error');
      } catch (_) {}
      rethrow;
    } finally {
      timeoutTimer.cancel();
      cancelToken?.removeListener(onCancel);
      await openSub.cancel();
      await earlyErrSub.cancel();
      await earlyCloseSub.cancel();
    }

    if (cancelToken?.isCancelled ?? false) {
      try {
        socket.close(1000, 'connect_cancelled');
      } catch (_) {}
      throw StateError('WebSocket connection cancelled for $uri');
    }
    transport._attachRuntimeListeners();
    return transport;
  }

  void _attachRuntimeListeners() {
    _subs.add(
      _socket.onMessage.listen((web.MessageEvent ev) {
        if (_closed) return;
        final data = ev.data;
        if (data != null && data.isA<JSString>()) {
          _messagesController.add((data as JSString).toDart);
        }
      }),
    );
    _subs.add(
      _socket.onError.listen((_) {
        if (!_doneCompleter.isCompleted) {
          _doneCompleter.completeError(StateError('WebSocket stream error'));
        }
      }),
    );
    _subs.add(
      _socket.onClose.listen((_) {
        _closed = true;
        if (!_doneCompleter.isCompleted) {
          _doneCompleter.complete();
        }
        if (!_messagesController.isClosed) {
          unawaited(_messagesController.close());
        }
      }),
    );
  }

  @override
  Stream<String> get messages => _messagesController.stream;

  @override
  Future<void> get done => _doneCompleter.future;

  @override
  bool get isClosed => _closed;

  @override
  void sendText(String payload) {
    if (_closed) return;
    _socket.send(payload.toJS);
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    for (final sub in _subs) {
      await sub.cancel();
    }
    _subs.clear();
    try {
      _socket.close(1000, 'client_closed');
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
}) =>
    _WebEquinoxWsTransport.connect(
      uri,
      connectTimeout: connectTimeout,
      cancelToken: cancelToken,
    );
