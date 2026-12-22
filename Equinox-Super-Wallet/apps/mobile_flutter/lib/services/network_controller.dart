import 'dart:async';
import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:http/http.dart' as http;
import 'dapp_request_service.dart';

enum EquinoxNetwork {
  mainnet,
  testnet,
}

@immutable
class EquinoxNetworkConfig {
  const EquinoxNetworkConfig._({
    required this.network,
    required this.name,
    required this.symbol,
    required this.chainId,
    required this.chainIdHex,
    required this.defaultRpcUrl,
    required this.addressPrefix,
    required this.addressVersionByte,
    required bool faucetEnabled,
    this.customRpcUrl,
  }) : _faucetEnabled = faucetEnabled;

  final EquinoxNetwork network;
  final String name;
  final String symbol;
  final int chainId;
  final String chainIdHex;
  final String defaultRpcUrl;
  final String addressPrefix;
  final int addressVersionByte;
  final bool _faucetEnabled;
  final String? customRpcUrl;

  static const EquinoxNetworkConfig mainnet = EquinoxNetworkConfig._(
    network: EquinoxNetwork.mainnet,
    name: 'Equinox Mainnet',
    symbol: 'EQX',
    chainId: 9333,
    chainIdHex: '0x2475',
    defaultRpcUrl: 'http://127.0.0.1:9333',
    addressPrefix: 'eqx',
    addressVersionByte: 0x21,
    faucetEnabled: false,
  );

  static const EquinoxNetworkConfig testnet = EquinoxNetworkConfig._(
    network: EquinoxNetwork.testnet,
    name: 'Equinox Testnet',
    symbol: 'tEQX',
    chainId: 9333,
    chainIdHex: '0x2475',
    defaultRpcUrl: 'https://equinox-core.onrender.com',
    addressPrefix: 'teqx',
    addressVersionByte: 0x6f,
    faucetEnabled: true,
  );

  static EquinoxNetworkConfig forNetwork(
    EquinoxNetwork network, {
    String? customRpcUrl,
  }) {
    final base = network == EquinoxNetwork.mainnet ? mainnet : testnet;
    final trimmed = customRpcUrl?.trim();
    if (trimmed == null || trimmed.isEmpty) return base;
    return base.copyWithCustomRpc(trimmed);
  }

  /// Mainnet strictly disables faucet functionality.
  bool get faucetEnabled =>
      network == EquinoxNetwork.mainnet ? false : _faucetEnabled;

  bool get isMainnet => network == EquinoxNetwork.mainnet;
  bool get isTestnet => network == EquinoxNetwork.testnet;
  String get atomicUnit => isTestnet ? 'teqi' : 'eqi';

  String get rpcUrl {
    final custom = customRpcUrl?.trim();
    if (custom != null && custom.isNotEmpty) return custom;
    return defaultRpcUrl;
  }

  int get defaultPort => isMainnet ? 9333 : 19333;

  int get rpcPort {
    final parsed = Uri.tryParse(rpcUrl);
    if (parsed != null && parsed.hasPort && parsed.port > 0) {
      return parsed.port;
    }
    return defaultPort;
  }

  String get rpcEndpointLabel {
    final parsed = Uri.tryParse(rpcUrl);
    if (parsed != null && parsed.hasPort && parsed.port > 0) {
      return 'RPC :${parsed.port}';
    }
    if (parsed?.scheme == 'https') {
      return 'RPC HTTPS';
    }
    return 'RPC :$defaultPort';
  }

  EquinoxNetworkConfig copyWithCustomRpc(String? url) {
    final normalized = normalizeRpcUrl(url, fallback: defaultRpcUrl);
    final hasOverride =
        url != null && url.trim().isNotEmpty && normalized != defaultRpcUrl;
    return EquinoxNetworkConfig._(
      network: network,
      name: name,
      symbol: symbol,
      chainId: chainId,
      chainIdHex: chainIdHex,
      defaultRpcUrl: defaultRpcUrl,
      addressPrefix: addressPrefix,
      addressVersionByte: addressVersionByte,
      faucetEnabled: network == EquinoxNetwork.mainnet ? false : _faucetEnabled,
      customRpcUrl: hasOverride ? normalized : null,
    );
  }

  static bool _isLoopbackHost(String host) {
    final lower = host.trim().toLowerCase();
    return lower == 'localhost' ||
        lower == '127.0.0.1' ||
        lower == '10.0.2.2' ||
        lower == '::1' ||
        lower == '[::1]';
  }

  static String normalizeRpcUrl(String? raw, {required String fallback}) {
    final trimmed = (raw ?? '').trim().replaceAll(RegExp(r'/+$'), '');
    if (trimmed.isEmpty || trimmed.contains(' ') || trimmed.contains('@')) {
      return fallback;
    }
    if (trimmed.startsWith('https://')) {
      return trimmed;
    }
    if (trimmed.startsWith('http://')) {
      final parsed = Uri.tryParse(trimmed);
      if (parsed == null || parsed.host.isEmpty) {
        return fallback;
      }
      if (_isLoopbackHost(parsed.host)) {
        return trimmed;
      }
      // Enforce HTTPS/TLS for all remote non-loopback RPC endpoints.
      return parsed.replace(scheme: 'https').toString();
    }
    final fallbackUri = Uri.tryParse(fallback);
    final fallbackPort =
        (fallbackUri != null && fallbackUri.hasPort) ? fallbackUri.port : 19333;
    if (trimmed.contains(':')) {
      final parsed = Uri.tryParse('http://$trimmed');
      if (parsed != null && _isLoopbackHost(parsed.host)) {
        return 'http://$trimmed';
      }
      return 'https://$trimmed';
    }
    final isLocalHost = _isLoopbackHost(trimmed) ||
        RegExp(r'^\d{1,3}(\.\d{1,3}){3}$').hasMatch(trimmed);
    if (!isLocalHost || fallbackUri?.scheme == 'https') {
      return 'https://$trimmed';
    }
    return 'http://$trimmed:$fallbackPort';
  }

  static EquinoxNetwork? tryParseChainId(
    String raw, {
    EquinoxNetwork? currentNetwork,
  }) {
    final normalized = raw.trim().toLowerCase();
    if (normalized == 'mainnet') {
      return EquinoxNetwork.mainnet;
    }
    if (normalized == 'testnet') {
      return EquinoxNetwork.testnet;
    }
    if (normalized == '0x2475' || normalized == '9333') {
      return currentNetwork ?? EquinoxNetwork.testnet;
    }
    if (normalized == '0x4b85' || normalized == '19333') {
      return EquinoxNetwork.testnet;
    }
    return null;
  }

  /// Validates that [address] matches this network's prefix (`eqx` vs `teqx`, or standard `E`)
  /// and rejects cross-network addresses with a clear error message.
  String? validateRecipientAddressError(String address) {
    final trimmed = address.trim();
    if (trimmed.isEmpty) {
      return 'Recipient address is required.';
    }
    final isStandardBase58 = trimmed.startsWith('E');
    if (isMainnet) {
      if (trimmed.startsWith('teqx')) {
        return 'Rejected Testnet address (teqx...) on Equinox Mainnet. '
            'Switch to Testnet or enter an eqx... or E... Mainnet address.';
      }
      if (!trimmed.startsWith('eqx') && !isStandardBase58) {
        return 'Invalid Equinox Mainnet recipient address: expected prefix "eqx" or "E".';
      }
    } else {
      if (trimmed.startsWith('eqx')) {
        return 'Rejected Mainnet address (eqx...) on Equinox Testnet. '
            'Switch to Mainnet or enter a teqx... or E... Testnet address.';
      }
      if (!trimmed.startsWith('teqx') && !isStandardBase58) {
        return 'Invalid Equinox Testnet recipient address: expected prefix "teqx" or "E".';
      }
    }
    if (trimmed.length < 10) {
      return 'Invalid Equinox recipient address: address is too short.';
    }
    return null;
  }

  bool isValidRecipientAddress(String address) =>
      validateRecipientAddressError(address) == null;
}

class NetworkController extends ChangeNotifier {
  NetworkController._();

  static final NetworkController instance = NetworkController._();

  static const Duration defaultRpcConnectTimeout = Duration(seconds: 25);
  static const Duration defaultRpcRequestTimeout = Duration(seconds: 25);

  static const _storage = FlutterSecureStorage(
    aOptions: AndroidOptions(encryptedSharedPreferences: true),
  );
  static const _storageKeyActiveNetwork = 'eqx_active_network_v1';
  static const _storageKeyMainnetRpc = 'eqx_rpc_override_mainnet_v1';
  static const _storageKeyTestnetRpc = 'eqx_rpc_override_testnet_v1';

  // Default to Testnet during testing/development, synchronized with equinox-core.
  EquinoxNetwork _activeNetwork = EquinoxNetwork.testnet;
  final Map<EquinoxNetwork, String?> _customRpcOverrides = {
    EquinoxNetwork.mainnet: null,
    EquinoxNetwork.testnet: null,
  };
  final List<VoidCallback> _cacheClearHooks = [];
  List<Map<String, dynamic>> _cachedBalances = [];
  List<Map<String, dynamic>> _cachedUtxos = [];
  List<Map<String, dynamic>> _cachedTransactions = [];
  int _cacheEpoch = 0;
  int _balanceRevision = 0;
  bool _initialized = false;
  bool _backgroundPollingEnabled = true;
  bool _nodeOnline = false;
  bool _checkingNodeHealth = false;
  int? _liveChainId;
  int? _liveTipHeight;
  String? _nodeHealthError;

  EquinoxNetwork get activeNetwork => _activeNetwork;
  int get cacheEpoch => _cacheEpoch;
  int get balanceRevision => _balanceRevision;
  bool get isInitialized => _initialized;
  bool get backgroundPollingEnabled => _backgroundPollingEnabled;
  bool get nodeOnline => _nodeOnline;
  bool get checkingNodeHealth => _checkingNodeHealth;
  int? get liveChainId => _liveChainId;
  int? get liveTipHeight => _liveTipHeight;
  String? get nodeHealthError => _nodeHealthError;
  List<Map<String, dynamic>> get cachedBalances =>
      List.unmodifiable(_cachedBalances);
  List<Map<String, dynamic>> get cachedUtxos => List.unmodifiable(_cachedUtxos);
  List<Map<String, dynamic>> get cachedTransactions =>
      List.unmodifiable(_cachedTransactions);

  void updateSessionCaches({
    List<Map<String, dynamic>>? balances,
    List<Map<String, dynamic>>? utxos,
    List<Map<String, dynamic>>? transactions,
  }) {
    if (balances != null) {
      _cachedBalances = List<Map<String, dynamic>>.from(balances);
    }
    if (utxos != null) {
      _cachedUtxos = List<Map<String, dynamic>>.from(utxos);
    }
    if (transactions != null) {
      _cachedTransactions = List<Map<String, dynamic>>.from(transactions);
    }
  }

  void clearSessionCaches() {
    _cachedBalances = [];
    _cachedUtxos = [];
    _cachedTransactions = [];
    _nodeOnline = false;
    _checkingNodeHealth = false;
    _liveChainId = null;
    _liveTipHeight = null;
    _nodeHealthError = null;
  }

  /// Signals listeners (such as the Dashboard) to re-fetch live balances
  /// without clearing network health state or switching epochs.
  void notifyBalanceUpdated() {
    _balanceRevision += 1;
    notifyListeners();
  }

  /// Updates live node height/chain metadata from WebSocket or lightweight sync
  /// without triggering a full network epoch reset.
  void applyLiveNodeUpdate({
    int? tipHeight,
    int? chainId,
    bool? nodeOnline,
  }) {
    var changed = false;
    if (tipHeight != null && tipHeight >= 0 && tipHeight != _liveTipHeight) {
      _liveTipHeight = tipHeight;
      changed = true;
    }
    if (chainId != null && chainId != _liveChainId) {
      _liveChainId = chainId;
      changed = true;
    }
    if (nodeOnline != null && nodeOnline != _nodeOnline) {
      _nodeOnline = nodeOnline;
      if (nodeOnline) {
        _nodeHealthError = null;
      }
      changed = true;
    }
    if (changed) {
      notifyListeners();
    }
  }

  static int? _parseIntField(dynamic raw) {
    if (raw is int) return raw;
    if (raw is num) return raw.toInt();
    if (raw is String) return int.tryParse(raw.trim());
    return null;
  }

  static bool _isTransientHealthError(Object error) {
    if (error is http.ClientException || error is TimeoutException) {
      return true;
    }
    final typeName = error.runtimeType.toString();
    if (typeName.contains('HandshakeException') ||
        typeName.contains('SocketException') ||
        typeName.contains('HttpException')) {
      return true;
    }
    final msg = error.toString();
    return msg.contains('HandshakeException') ||
        msg.contains('SocketException') ||
        msg.contains('Connection closed before full header');
  }

  Future<bool> refreshNodeHealth({http.Client? httpClient}) async {
    final requestEpoch = _cacheEpoch;
    final activeConfig = config;
    final targetUri = Uri.parse(activeConfig.rpcUrl);

    await Future<void>.microtask(() {});
    if (requestEpoch != _cacheEpoch) {
      return _nodeOnline;
    }

    _checkingNodeHealth = true;
    notifyListeners();

    String? lastError;
    for (final method in const <String>[
      'eqx_getMetrics',
      'eqx_getChainInfo',
      'eqx_getNodeStatus',
    ]) {
      for (var attempt = 0; attempt <= 2; attempt++) {
        final client = httpClient ?? http.Client();
        final ownsClient = httpClient == null;
        try {
          final response = await client
              .post(
                targetUri,
                headers: const {
                  'Content-Type': 'application/json',
                  'Connection': 'close',
                },
                body: jsonEncode({
                  'jsonrpc': '2.0',
                  'id': DateTime.now().millisecondsSinceEpoch,
                  'method': method,
                  'params': const <dynamic>[],
                }),
              )
              .timeout(defaultRpcRequestTimeout);

          if (response.statusCode != 200) {
            lastError = 'HTTP ${response.statusCode}';
            break;
          }

          final decoded = jsonDecode(response.body);
          if (decoded is! Map<String, dynamic> || decoded['error'] != null) {
            lastError = decoded is Map ? '${decoded['error']}' : 'RPC error';
            break;
          }
          final result = decoded['result'];
          if (result is! Map<String, dynamic>) {
            lastError = 'Malformed RPC result';
            break;
          }

          final tipHeight =
              _parseIntField(result['tip_height'] ?? result['best_height']);
          if (tipHeight == null) {
            lastError = 'Missing tip_height / best_height';
            break;
          }
          final remoteChainId = _parseIntField(result['chain_id']);

          if (requestEpoch != _cacheEpoch) {
            return _nodeOnline;
          }
          _nodeOnline = true;
          _checkingNodeHealth = false;
          _liveChainId = remoteChainId ?? activeConfig.chainId;
          _liveTipHeight = tipHeight;
          _nodeHealthError = null;
          notifyListeners();
          return true;
        } catch (e) {
          lastError = e.toString();
          if (attempt < 2 && _isTransientHealthError(e)) {
            continue;
          }
          break;
        } finally {
          if (ownsClient) {
            client.close();
          }
        }
      }
    }

    if (requestEpoch == _cacheEpoch) {
      _nodeOnline = false;
      _checkingNodeHealth = false;
      _liveChainId = null;
      _liveTipHeight = null;
      _nodeHealthError = lastError;
      notifyListeners();
    }
    return false;
  }

  EquinoxNetworkConfig get config => EquinoxNetworkConfig.forNetwork(
        _activeNetwork,
        customRpcUrl: _customRpcOverrides[_activeNetwork],
      );

  EquinoxNetworkConfig configFor(EquinoxNetwork network) =>
      EquinoxNetworkConfig.forNetwork(
        network,
        customRpcUrl: _customRpcOverrides[network],
      );

  String get networkName => config.name;
  String get symbol => config.symbol;
  int get chainId => config.chainId;
  String get chainIdHex => config.chainIdHex;
  String get rpcUrl => config.rpcUrl;
  int get rpcPort => config.rpcPort;
  String get addressPrefix => config.addressPrefix;
  bool get faucetEnabled => config.faucetEnabled;
  bool get isMainnet => config.isMainnet;
  bool get isTestnet => config.isTestnet;

  String? customRpcOverrideFor(EquinoxNetwork network) =>
      _customRpcOverrides[network];

  String? validateRecipientAddress(String address) =>
      config.validateRecipientAddressError(address);

  void registerCacheClearHook(VoidCallback hook) {
    if (!_cacheClearHooks.contains(hook)) {
      _cacheClearHooks.add(hook);
    }
  }

  void unregisterCacheClearHook(VoidCallback hook) {
    _cacheClearHooks.remove(hook);
  }

  Future<void> initialize() async {
    try {
      final savedNet = await _safeRead(_storageKeyActiveNetwork);
      if (savedNet == EquinoxNetwork.mainnet.name) {
        _activeNetwork = EquinoxNetwork.mainnet;
      } else if (savedNet == EquinoxNetwork.testnet.name) {
        _activeNetwork = EquinoxNetwork.testnet;
      }

      final mainnetRpc = await _safeRead(_storageKeyMainnetRpc);
      final testnetRpc = await _safeRead(_storageKeyTestnetRpc);
      _customRpcOverrides[EquinoxNetwork.mainnet] =
          (mainnetRpc != null && mainnetRpc.trim().isNotEmpty)
              ? mainnetRpc.trim()
              : null;
      _customRpcOverrides[EquinoxNetwork.testnet] =
          (testnetRpc != null && testnetRpc.trim().isNotEmpty)
              ? testnetRpc.trim()
              : null;

      final webChain = await DappRequestService.loadActiveChain();
      if (webChain != null) {
        final parsed = EquinoxNetworkConfig.tryParseChainId(
          webChain,
          currentNetwork:
              savedNet == EquinoxNetwork.mainnet.name ? _activeNetwork : null,
        );
        if (parsed != null) {
          _activeNetwork = parsed;
        }
      }
      _initialized = true;
      await _syncDappProviderChain();
      notifyListeners();
      if (_backgroundPollingEnabled) {
        unawaited(refreshNodeHealth());
      }
    } catch (error, stackTrace) {
      _initialized = true;
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stackTrace,
          library: 'network controller',
          context: ErrorDescription('while initializing network configuration'),
        ),
      );
    }
  }

  Future<void> switchNetwork(EquinoxNetwork network) async {
    final changed = _activeNetwork != network;
    _activeNetwork = network;
    _cacheEpoch += 1;
    clearSessionCaches();
    _runCacheClearHooks();
    notifyListeners();

    await _safeWrite(_storageKeyActiveNetwork, network.name);
    if (changed) {
      await _syncDappProviderChain();
    }
    if (_backgroundPollingEnabled) {
      unawaited(refreshNodeHealth());
    }
  }

  Future<void> switchByChainId(String chainIdHexOrDecimal) async {
    final parsed = EquinoxNetworkConfig.tryParseChainId(
      chainIdHexOrDecimal,
      currentNetwork: _activeNetwork,
    );
    if (parsed == null) {
      throw FormatException(
        'Unsupported Equinox chain ID: $chainIdHexOrDecimal',
      );
    }
    await switchNetwork(parsed);
  }

  Future<void> setCustomRpcUrl(EquinoxNetwork network, String? url) async {
    final base = EquinoxNetworkConfig.forNetwork(network);
    final trimmed = url?.trim();
    String? stored;
    if (trimmed != null && trimmed.isNotEmpty) {
      final normalized = EquinoxNetworkConfig.normalizeRpcUrl(
        trimmed,
        fallback: base.defaultRpcUrl,
      );
      if (normalized != base.defaultRpcUrl) {
        stored = normalized;
      }
    }
    _customRpcOverrides[network] = stored;
    final key = network == EquinoxNetwork.mainnet
        ? _storageKeyMainnetRpc
        : _storageKeyTestnetRpc;
    if (stored == null) {
      await _safeDelete(key);
    } else {
      await _safeWrite(key, stored);
    }
    if (_activeNetwork == network) {
      _cacheEpoch += 1;
      clearSessionCaches();
      _runCacheClearHooks();
      notifyListeners();
      if (_backgroundPollingEnabled) {
        unawaited(refreshNodeHealth());
      }
    } else {
      notifyListeners();
    }
  }

  @visibleForTesting
  void setBackgroundPollingEnabled(bool enabled) {
    _backgroundPollingEnabled = enabled;
  }

  @visibleForTesting
  void resetForTesting({
    EquinoxNetwork network = EquinoxNetwork.testnet,
    Map<EquinoxNetwork, String?>? customRpcOverrides,
    bool backgroundPollingEnabled = true,
  }) {
    _activeNetwork = network;
    _customRpcOverrides[EquinoxNetwork.mainnet] =
        customRpcOverrides?[EquinoxNetwork.mainnet];
    _customRpcOverrides[EquinoxNetwork.testnet] =
        customRpcOverrides?[EquinoxNetwork.testnet];
    _cacheEpoch = 0;
    _balanceRevision = 0;
    _initialized = false;
    _backgroundPollingEnabled = backgroundPollingEnabled;
    clearSessionCaches();
    _runCacheClearHooks();
    notifyListeners();
  }

  void _runCacheClearHooks() {
    for (final hook in List<VoidCallback>.from(_cacheClearHooks)) {
      try {
        hook();
      } catch (_) {}
    }
  }

  Future<void> _syncDappProviderChain() async {
    try {
      await DappRequestService.syncActiveChain(chainIdHex);
    } catch (_) {}
  }

  Future<String?> _safeRead(String key) async {
    try {
      return await _storage.read(key: key);
    } on MissingPluginException {
      return null;
    } on UnimplementedError {
      return null;
    }
  }

  Future<void> _safeWrite(String key, String value) async {
    try {
      await _storage.write(key: key, value: value);
    } on MissingPluginException {
      // Allow unit/widget tests without platform secure-storage mock.
    } on UnimplementedError {
      // Allow environments without secure-storage implementation.
    }
  }

  Future<void> _safeDelete(String key) async {
    try {
      await _storage.delete(key: key);
    } on MissingPluginException {
      // Allow unit/widget tests without platform secure-storage mock.
    } on UnimplementedError {
      // Allow environments without secure-storage implementation.
    }
  }
}
