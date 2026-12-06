import 'dart:convert';
import 'package:http/http.dart' as http;

class MarketFeedService {
  MarketFeedService._();

  static const List<String> _binanceHosts = [
    'data-api.binance.vision',
    'api.binance.com',
  ];

  static Future<dynamic> getBinanceJson(
    String path,
    Map<String, String> query,
  ) async {
    for (final host in _binanceHosts) {
      try {
        final uri = Uri.https(host, path, query);
        final res = await http.get(uri).timeout(const Duration(seconds: 5));
        if (res.statusCode == 200 && res.body.isNotEmpty) {
          return jsonDecode(res.body);
        }
      } catch (_) {
        // Try next mirror host.
      }
    }
    return null;
  }

  static Future<dynamic> getCoinbaseJson(
    String path, [
    Map<String, String>? query,
  ]) async {
    try {
      final uri = Uri.https('api.exchange.coinbase.com', path, query);
      final res = await http
          .get(uri, headers: const {'Accept': 'application/json'})
          .timeout(const Duration(seconds: 6));
      if (res.statusCode == 200 && res.body.isNotEmpty) {
        return jsonDecode(res.body);
      }
    } catch (_) {}
    return null;
  }
}