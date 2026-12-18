import 'equinox_ws_transport.dart';

Future<EquinoxWsTransport> connectPlatformWebSocket(
  Uri uri, {
  Duration connectTimeout = const Duration(seconds: 6),
  EquinoxWsCancelToken? cancelToken,
}) {
  throw UnsupportedError(
    'WebSocket transport is not supported on this Dart platform.',
  );
}
