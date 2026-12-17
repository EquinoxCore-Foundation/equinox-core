import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'network_controller.dart';

/// Supported natural-language and deep-link wallet intent types.
enum EquinoxIntentKind { swap, send }

/// Origin of a parsed wallet intent.
enum EquinoxIntentSource { aiCommandBar, deepLink }

/// Normalized payload extracted from an AI Intent command or `equinox://` link.
@immutable
class EquinoxParsedIntent {
  const EquinoxParsedIntent({
    required this.kind,
    required this.source,
    required this.rawInput,
    this.amount,
    this.fromToken,
    this.toToken,
    this.asset,
    this.recipient,
    this.feeTierBps,
    this.hookId,
    this.memo,
    this.networkHint,
    this.origin,
  });

  final EquinoxIntentKind kind;
  final EquinoxIntentSource source;
  final String rawInput;
  final double? amount;
  final String? fromToken;
  final String? toToken;
  final String? asset;
  final String? recipient;
  final int? feeTierBps;
  final String? hookId;
  final String? memo;
  final String? networkHint;
  final String? origin;

  /// Human-readable amount string stripped of unnecessary trailing zeroes.
  String get amountText {
    final val = amount;
    if (val == null || !val.isFinite || val <= 0) return '';
    if (val == val.roundToDouble()) {
      return val.toInt().toString();
    }
    return val
        .toStringAsFixed(8)
        .replaceFirst(RegExp(r'0+$'), '')
        .replaceFirst(RegExp(r'\.$'), '');
  }

  /// Normalizes common token tickers while preserving Testnet `t`-prefixes.
  static String normalizeToken(String raw) {
    final trimmed = raw.trim();
    switch (trimmed.toLowerCase()) {
      case 'teqx':
        return 'tEQX';
      case 'eqx':
        return 'EQX';
      case 'tusdt':
        return 'tUSDT';
      case 'usdt':
        return 'USDT';
      case 'tusdc':
        return 'tUSDC';
      case 'usdc':
        return 'USDC';
      default:
        return trimmed.toUpperCase();
    }
  }

  /// Strips Testnet `t` prefix for canonical DEX pool matching (`tEQX` -> `EQX`).
  static String canonicalPoolSymbol(String raw) {
    final norm = normalizeToken(raw);
    switch (norm) {
      case 'tEQX':
        return 'EQX';
      case 'tUSDT':
        return 'USDT';
      case 'tUSDC':
        return 'USDC';
      default:
        return norm;
    }
  }
}

/// Parses natural-language commands from the Dashboard AI Intent Command Bar.
class EquinoxIntentParser {
  static final RegExp _swapAmountFirstRe = RegExp(
    r'^(?:swap|convert|exchange|trade)\s+(\d+(?:\.\d+)?)\s+([a-zA-Z0-9_.\-]+)\s+(?:to|for|into|->|=>)\s+([a-zA-Z0-9_.\-]+)(?:\s+(.*))?$',
    caseSensitive: false,
  );

  static final RegExp _swapPairFirstRe = RegExp(
    r'^(?:swap|convert|exchange|trade)\s+([a-zA-Z0-9_.\-]+)\s+(?:to|for|into|->|=>)\s+([a-zA-Z0-9_.\-]+)\s+(\d+(?:\.\d+)?)(?:\s+(.*))?$',
    caseSensitive: false,
  );

  static final RegExp _sendWithAssetRe = RegExp(
    r'^(?:send|pay|transfer)\s+(\d+(?:\.\d+)?)\s+([a-zA-Z0-9_.\-]+)\s+(?:to|->|=>)\s+(\S+)(?:\s+(?:memo|note)\s+(.+))?$',
    caseSensitive: false,
  );

  static final RegExp _sendDefaultAssetRe = RegExp(
    r'^(?:send|pay|transfer)\s+(\d+(?:\.\d+)?)\s+(?:to|->|=>)\s+(\S+)(?:\s+(?:memo|note)\s+(.+))?$',
    caseSensitive: false,
  );

  /// Returns a parsed intent for [input], or `null` if [input] is unrecognized.
  static EquinoxParsedIntent? tryParseCommand(String input) {
    final trimmed = input.trim();
    if (trimmed.isEmpty) return null;

    if (EquinoxDeepLinkParser.isEquinoxDeepLink(trimmed)) {
      return EquinoxDeepLinkParser.tryParse(trimmed);
    }

    final swapA = _swapAmountFirstRe.firstMatch(trimmed);
    if (swapA != null) {
      return _buildSwapIntent(
        rawInput: trimmed,
        amountRaw: swapA.group(1)!,
        fromRaw: swapA.group(2)!,
        toRaw: swapA.group(3)!,
        tail: swapA.group(4),
      );
    }

    final swapB = _swapPairFirstRe.firstMatch(trimmed);
    if (swapB != null) {
      return _buildSwapIntent(
        rawInput: trimmed,
        amountRaw: swapB.group(3)!,
        fromRaw: swapB.group(1)!,
        toRaw: swapB.group(2)!,
        tail: swapB.group(4),
      );
    }

    final sendA = _sendWithAssetRe.firstMatch(trimmed);
    if (sendA != null) {
      return _buildSendIntent(
        rawInput: trimmed,
        amountRaw: sendA.group(1)!,
        assetRaw: sendA.group(2)!,
        recipientRaw: sendA.group(3)!,
        memoRaw: sendA.group(4),
      );
    }

    final sendB = _sendDefaultAssetRe.firstMatch(trimmed);
    if (sendB != null) {
      return _buildSendIntent(
        rawInput: trimmed,
        amountRaw: sendB.group(1)!,
        assetRaw: NetworkController.instance.symbol,
        recipientRaw: sendB.group(2)!,
        memoRaw: sendB.group(3),
      );
    }

    return null;
  }

  /// Parses [input] or throws a [FormatException] with usage hints.
  static EquinoxParsedIntent parseCommand(String input) {
    final parsed = tryParseCommand(input);
    if (parsed == null) {
      throw const FormatException(
        'Unrecognized intent. Try "swap 10 tUSDT to tEQX" or "send 5 tEQX to <address>".',
      );
    }
    return parsed;
  }

  static EquinoxParsedIntent? _buildSwapIntent({
    required String rawInput,
    required String amountRaw,
    required String fromRaw,
    required String toRaw,
    String? tail,
  }) {
    final amount = double.tryParse(amountRaw);
    if (amount == null || !amount.isFinite || amount <= 0) return null;

    final fromToken = EquinoxParsedIntent.normalizeToken(fromRaw);
    final toToken = EquinoxParsedIntent.normalizeToken(toRaw);
    if (fromToken.isEmpty || toToken.isEmpty || fromToken == toToken) {
      return null;
    }

    final lowerTail = (tail ?? '').toLowerCase();
    int? feeTierBps;
    if (lowerTail.contains('0.03') ||
        lowerTail.contains('3bps') ||
        lowerTail.contains('3 bps') ||
        lowerTail.contains('stable')) {
      feeTierBps = 3;
    } else if (lowerTail.contains('0.90') ||
        lowerTail.contains('90bps') ||
        lowerTail.contains('90 bps') ||
        lowerTail.contains('volatile')) {
      feeTierBps = 90;
    } else if (lowerTail.contains('0.30') ||
        lowerTail.contains('30bps') ||
        lowerTail.contains('30 bps') ||
        lowerTail.contains('standard')) {
      feeTierBps = 30;
    }

    String? hookId;
    if (lowerTail.contains('anti-whale') || lowerTail.contains('anti_whale')) {
      hookId = 'anti_whale_2pct';
    } else if (lowerTail.contains('auto-dca') ||
        lowerTail.contains('auto_dca') ||
        lowerTail.contains('dca')) {
      hookId = 'auto_dca';
    }

    final networkHint = (fromToken.startsWith('t') || toToken.startsWith('t'))
        ? 'testnet'
        : null;

    return EquinoxParsedIntent(
      kind: EquinoxIntentKind.swap,
      source: EquinoxIntentSource.aiCommandBar,
      rawInput: rawInput,
      amount: amount,
      fromToken: fromToken,
      toToken: toToken,
      feeTierBps: feeTierBps,
      hookId: hookId,
      networkHint: networkHint,
    );
  }

  static EquinoxParsedIntent? _buildSendIntent({
    required String rawInput,
    required String amountRaw,
    required String assetRaw,
    required String recipientRaw,
    String? memoRaw,
  }) {
    final amount = double.tryParse(amountRaw);
    if (amount == null || !amount.isFinite || amount <= 0) return null;

    final asset = EquinoxParsedIntent.normalizeToken(assetRaw);
    final recipient = recipientRaw.trim();
    if (asset.isEmpty || recipient.isEmpty) return null;

    final lowerRecipient = recipient.toLowerCase();
    final networkHint =
        (asset == 'tEQX' || lowerRecipient.startsWith('teqx'))
            ? 'testnet'
            : (asset == 'EQX' || lowerRecipient.startsWith('eqx'))
                ? 'mainnet'
                : null;

    return EquinoxParsedIntent(
      kind: EquinoxIntentKind.send,
      source: EquinoxIntentSource.aiCommandBar,
      rawInput: rawInput,
      amount: amount,
      asset: asset,
      recipient: recipient,
      memo: memoRaw?.trim().isEmpty == true ? null : memoRaw?.trim(),
      networkHint: networkHint,
    );
  }
}

/// Parses `equinox://swap` and `equinox://pay` (plus `equinox:<address>`) URIs.
class EquinoxDeepLinkParser {
  /// Returns true when [raw] uses the `equinox` URI scheme.
  static bool isEquinoxDeepLink(String raw) {
    final trimmed = raw.trim().toLowerCase();
    return trimmed.startsWith('equinox://') || trimmed.startsWith('equinox:');
  }

  /// Parses [raw] or returns `null` when invalid or unsupported.
  static EquinoxParsedIntent? tryParse(String raw) {
    try {
      return parse(raw);
    } on FormatException {
      return null;
    }
  }

  /// Parses a raw deep-link string and validates required scheme and values.
  static EquinoxParsedIntent parse(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) {
      throw const FormatException('Deep link URI cannot be empty.');
    }
    final uri = Uri.tryParse(trimmed);
    if (uri == null || uri.scheme.toLowerCase() != 'equinox') {
      throw FormatException('Invalid Equinox deep link scheme: $trimmed');
    }
    return parseUri(uri, rawInput: trimmed);
  }

  /// Parses an already-constructed `equinox` [Uri].
  static EquinoxParsedIntent parseUri(Uri uri, {String? rawInput}) {
    if (uri.scheme.toLowerCase() != 'equinox') {
      throw FormatException('Unsupported deep link scheme: ${uri.scheme}');
    }

    final qp = _lowercaseParams(uri.queryParameters);
    final host = uri.host.trim().toLowerCase();
    final raw = rawInput ?? uri.toString();

    if (host == 'swap') {
      return _parseSwapUri(uri, qp, raw);
    }
    if (host == 'pay' || host == 'send' || host == 'transfer') {
      return _parsePayUri(uri, qp, raw);
    }
    // Supports legacy pay links like `equinox:teqx1abc...?amount=5&chain=9333`.
    if (host.isEmpty && uri.path.trim().isNotEmpty) {
      return _parsePayUri(uri, qp, raw, pathAsRecipient: uri.path.trim());
    }

    throw FormatException('Unsupported equinox:// deep link action: "$host".');
  }

  static EquinoxParsedIntent _parseSwapUri(
    Uri uri,
    Map<String, String> qp,
    String raw,
  ) {
    final fromRaw = _firstNonEmpty(qp, const [
      'from',
      'fromtoken',
      'from_token',
      'input',
      'tokenin',
      'token_in',
      'sell',
    ]);
    final toRaw = _firstNonEmpty(qp, const [
      'to',
      'totoken',
      'to_token',
      'output',
      'tokenout',
      'token_out',
      'buy',
    ]);
    final amountStr = _firstNonEmpty(qp, const [
      'amount',
      'amt',
      'amountin',
      'amount_in',
      'value',
    ]);
    final amount = _parseOptionalPositiveDouble(amountStr, field: 'amount');
    final feeStr = _firstNonEmpty(qp, const [
      'fee_tier_bps',
      'feetierbps',
      'feetier',
      'fee_tier',
      'fee',
    ]);
    final feeTierBps = _parseFeeTierBps(feeStr);
    final hookId = _firstNonEmpty(qp, const ['hook_id', 'hookid', 'hook']);
    final networkHint = _firstNonEmpty(
      qp,
      const ['network', 'chain', 'chainid', 'chain_id'],
    );
    final origin = _firstNonEmpty(qp, const ['origin', 'dapp', 'source', 'wc']);

    final fromToken =
        fromRaw == null ? null : EquinoxParsedIntent.normalizeToken(fromRaw);
    final toToken =
        toRaw == null ? null : EquinoxParsedIntent.normalizeToken(toRaw);

    if (fromToken != null && toToken != null && fromToken == toToken) {
      throw const FormatException(
        'Deep link swap requires two different tokens.',
      );
    }

    return EquinoxParsedIntent(
      kind: EquinoxIntentKind.swap,
      source: EquinoxIntentSource.deepLink,
      rawInput: raw,
      amount: amount,
      fromToken: fromToken,
      toToken: toToken,
      feeTierBps: feeTierBps,
      hookId: hookId,
      networkHint: networkHint ?? _inferNetworkHint(fromToken, toToken),
      origin: origin,
    );
  }

  static EquinoxParsedIntent _parsePayUri(
    Uri uri,
    Map<String, String> qp,
    String raw, {
    String? pathAsRecipient,
  }) {
    final recipientFromPath = pathAsRecipient ??
        (uri.pathSegments.isNotEmpty ? uri.pathSegments.first.trim() : null);
    final recipient = _firstNonEmpty(
          qp,
          const ['to', 'recipient', 'address', 'addr'],
        ) ??
        recipientFromPath;
    if (recipient == null || recipient.isEmpty) {
      throw const FormatException(
        'Deep link equinox://pay requires a recipient address or handle.',
      );
    }

    final amountStr =
        _firstNonEmpty(qp, const ['amount', 'amt', 'value']);
    final amount = _parseOptionalPositiveDouble(amountStr, field: 'amount');
    final assetRaw = _firstNonEmpty(
      qp,
      const ['asset', 'token', 'symbol', 'currency'],
    );
    final memo = _firstNonEmpty(qp, const ['memo', 'note', 'message']);
    final networkHint = _firstNonEmpty(
      qp,
      const ['network', 'chain', 'chainid', 'chain_id'],
    );
    final origin = _firstNonEmpty(qp, const ['origin', 'dapp', 'source', 'wc']);

    final inferredAsset = assetRaw != null
        ? EquinoxParsedIntent.normalizeToken(assetRaw)
        : (recipient.toLowerCase().startsWith('teqx')
            ? 'tEQX'
            : recipient.toLowerCase().startsWith('eqx')
                ? 'EQX'
                : NetworkController.instance.symbol);

    return EquinoxParsedIntent(
      kind: EquinoxIntentKind.send,
      source: EquinoxIntentSource.deepLink,
      rawInput: raw,
      amount: amount,
      asset: inferredAsset,
      recipient: recipient,
      memo: memo,
      networkHint:
          networkHint ?? _inferNetworkHint(inferredAsset, recipient),
      origin: origin,
    );
  }

  static Map<String, String> _lowercaseParams(Map<String, String> params) {
    final result = <String, String>{};
    for (final entry in params.entries) {
      result[entry.key.trim().toLowerCase()] = entry.value.trim();
    }
    return result;
  }

  static String? _firstNonEmpty(Map<String, String> map, List<String> keys) {
    for (final k in keys) {
      final v = map[k];
      if (v != null && v.isNotEmpty) return v;
    }
    return null;
  }

  static double? _parseOptionalPositiveDouble(
    String? raw, {
    required String field,
  }) {
    if (raw == null || raw.isEmpty) return null;
    final parsed = double.tryParse(raw);
    if (parsed == null || !parsed.isFinite || parsed <= 0) {
      throw FormatException('Invalid deep link $field value: "$raw".');
    }
    return parsed;
  }

  static int? _parseFeeTierBps(String? raw) {
    if (raw == null || raw.isEmpty) return null;
    final parsed = int.tryParse(raw);
    if (parsed == 3 || parsed == 30 || parsed == 90) return parsed;
    switch (raw.toLowerCase()) {
      case 'stable':
      case '0.03%':
        return 3;
      case 'standard':
      case '0.30%':
        return 30;
      case 'volatile':
      case '0.90%':
        return 90;
      default:
        return null;
    }
  }

  static String? _inferNetworkHint(String? a, String? b) {
    final values = [a ?? '', b ?? ''];
    for (final v in values) {
      final lower = v.trim().toLowerCase();
      if (lower.startsWith('teqx') || lower == 'tusdt' || lower == 'tusdc') {
        return 'testnet';
      }
      if (lower.startsWith('eqx') && lower != 'eqx') {
        return 'mainnet';
      }
    }
    return null;
  }
}

/// Shared coordinator pushing Swap prefill intents into live [EqxSwapScreen] instances.
class EquinoxIntentController extends ChangeNotifier {
  EquinoxIntentController._();

  static final EquinoxIntentController instance = EquinoxIntentController._();

  EquinoxParsedIntent? _pendingSwapPrefill;
  int _revision = 0;

  EquinoxParsedIntent? get pendingSwapPrefill => _pendingSwapPrefill;
  int get revision => _revision;

  void queueSwapPrefill(EquinoxParsedIntent intent) {
    if (intent.kind != EquinoxIntentKind.swap) return;
    _pendingSwapPrefill = intent;
    _revision += 1;
    notifyListeners();
  }

  EquinoxParsedIntent? consumeSwapPrefill() {
    final next = _pendingSwapPrefill;
    _pendingSwapPrefill = null;
    return next;
  }

  @visibleForTesting
  void resetForTest() {
    _pendingSwapPrefill = null;
    _revision = 0;
  }
}

/// Manages incoming `equinox://swap` and `equinox://pay` wallet-connect deep links.
class EquinoxDeepLinkController extends ChangeNotifier {
  EquinoxDeepLinkController._();

  static final EquinoxDeepLinkController instance =
      EquinoxDeepLinkController._();

  static const MethodChannel _channel = MethodChannel(
    'com.equinox.wallet/deeplink',
  );

  EquinoxParsedIntent? _pendingIntent;
  bool _initialized = false;

  EquinoxParsedIntent? get pendingIntent => _pendingIntent;

  /// Binds native platform method channel events and inspects launch `Uri.base`.
  Future<void> initialize() async {
    if (_initialized) return;
    _initialized = true;

    _channel.setMethodCallHandler((call) async {
      if (call.method == 'onDeepLink' && call.arguments is String) {
        try {
          await handleUriString(call.arguments as String);
        } catch (_) {}
      }
    });

    try {
      final initialLink = await _channel.invokeMethod<String>('getInitialLink');
      if (initialLink != null && initialLink.trim().isNotEmpty) {
        await handleUriString(initialLink);
        return;
      }
    } catch (_) {
      // MissingPluginException is expected on web/tests/platforms without handler.
    }

    await inspectUri(Uri.base);
  }

  /// Checks whether [uri] itself or its `deeplink` / `uri` query parameter carries an Equinox URI.
  Future<EquinoxParsedIntent?> inspectUri(Uri uri) async {
    if (uri.scheme.toLowerCase() == 'equinox') {
      final parsed = EquinoxDeepLinkParser.parseUri(uri);
      await _activateIntent(parsed);
      return parsed;
    }
    final nested =
        uri.queryParameters['deeplink'] ?? uri.queryParameters['uri'];
    if (nested != null && EquinoxDeepLinkParser.isEquinoxDeepLink(nested)) {
      return handleUriString(nested);
    }
    return null;
  }

  /// Parses [raw], switches network if requested, and broadcasts the deep-link intent.
  Future<EquinoxParsedIntent> handleUriString(String raw) async {
    final parsed = EquinoxDeepLinkParser.parse(raw);
    await _activateIntent(parsed);
    return parsed;
  }

  Future<void> _activateIntent(EquinoxParsedIntent parsed) async {
    // Security: never silently switch the wallet between Testnet and Mainnet from an
    // external equinox:// deep link without explicit user confirmation.
    _pendingIntent = parsed;
    notifyListeners();
  }

  /// Ensures [NetworkController] matches explicit network hints from commands or deep links.
  static Future<void> applyNetworkHintIfNeeded(String? networkHint) async {
    if (networkHint == null || networkHint.trim().isEmpty) return;
    final lower = networkHint.trim().toLowerCase();
    final ctrl = NetworkController.instance;
    if (lower == 'testnet' && !ctrl.isTestnet) {
      await ctrl.switchNetwork(EquinoxNetwork.testnet);
      return;
    }
    if (lower == 'mainnet' && !ctrl.isMainnet) {
      await ctrl.switchNetwork(EquinoxNetwork.mainnet);
      return;
    }
    final mapped = EquinoxNetworkConfig.tryParseChainId(
      lower,
      currentNetwork: ctrl.activeNetwork,
    );
    if (mapped != null && mapped != ctrl.activeNetwork) {
      await ctrl.switchNetwork(mapped);
    }
  }

  EquinoxParsedIntent? consumePendingIntent() {
    final next = _pendingIntent;
    _pendingIntent = null;
    return next;
  }

  @visibleForTesting
  void resetForTest() {
    _pendingIntent = null;
  }
}
