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
  static Future<DappWalletRequest?> loadPendingRequest(
          String requestId) async =>
      null;

  static Future<void> respond({
    required String requestId,
    required bool approved,
    dynamic result,
    String? chainId,
    Map<String, dynamic>? error,
  }) async {
    throw UnsupportedError('dApp request responses are only available on web.');
  }

  static Future<String?> loadActiveChain() async => null;

  static Future<void> syncActiveChain(String chainIdHex) async {}
}
