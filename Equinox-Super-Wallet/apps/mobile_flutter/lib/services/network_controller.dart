import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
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
    defaultRpcUrl: 'http://127.0.0.1:19333',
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

  static String normalizeRpcUrl(String? raw, {required String fallback}) {
    final trimmed = (raw ?? '').trim();
    if (trimmed.isEmpty || trimmed.contains(' ')) {
      return fallback;
    }
    if (trimmed.startsWith('http://') || trimmed.startsWith('https://')) {
      return trimmed;
    }
    final fallbackPort = Uri.tryParse(fallback)?.port ?? 19333;
    if (trimmed.contains(':')) {
      return 'http://$trimmed';
    }
    return 'http://$trimmed:$fallbackPort';
  }

  static EquinoxNetwork? tryParseChainId(String raw) {
    final normalized = raw.trim().toLowerCase();
    if (normalized == '0x2475' || normalized == '9333') {
      return EquinoxNetwork.testnet;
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
    final lower = trimmed.toLowerCase();
    if (isMainnet) {
      if (lower.startsWith('teqx')) {
        return 'Rejected Testnet address (teqx...) on Equinox Mainnet. '
            'Switch to Testnet or enter an eqx... or E... Mainnet address.';
      }
      if (!lower.startsWith('eqx') && !trimmed.startsWith('E')) {
        return 'Invalid Equinox Mainnet recipient address: expected prefix "eqx" or "E".';
      }
    } else {
      if (lower.startsWith('eqx')) {
        return 'Rejected Mainnet address (eqx...) on Equinox Testnet. '
            'Switch to Mainnet or enter a teqx... or E... Testnet address.';
      }
      if (!lower.startsWith('teqx') && !trimmed.startsWith('E')) {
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
  bool _initialized = false;
  bool _backgroundPollingEnabled = true;

  EquinoxNetwork get activeNetwork => _activeNetwork;
  int get cacheEpoch => _cacheEpoch;
  bool get isInitialized => _initialized;
  bool get backgroundPollingEnabled => _backgroundPollingEnabled;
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
        final parsed = EquinoxNetworkConfig.tryParseChainId(webChain);
        if (parsed != null) {
          _activeNetwork = parsed;
        }
      }
      _initialized = true;
      await _syncDappProviderChain();
      notifyListeners();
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
  }

  Future<void> switchByChainId(String chainIdHexOrDecimal) async {
    final parsed = EquinoxNetworkConfig.tryParseChainId(chainIdHexOrDecimal);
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
