import 'dart:convert';
import 'package:http/http.dart' as http;

/// Supported swap route providers
enum SwapProvider { lifi, changeNow, equinoxDex, preview }

/// Coin metadata for the swap aggregator
class SwapCoin {
  final String symbol;
  final String name;
  final String? chainHint; // e.g. 'ETH', 'SOL', 'BSC', 'EQX', 'BTC'

  const SwapCoin({required this.symbol, required this.name, this.chainHint});

  @override
  bool operator ==(Object other) =>
      identical(this, other) || (other is SwapCoin && other.symbol == symbol);

  @override
  int get hashCode => symbol.hashCode;
}

/// A single swap quote returned by the aggregator
class SwapQuote {
  final SwapProvider provider;
  final String fromSymbol;
  final String toSymbol;
  final double inputAmount;
  final double estimatedOutput;
  final double platformFeePct;
  final double platformFeeAmount;
  final String estimatedTime; // human-readable ETA
  final String routeDescription;
  /// Whether this rate came from a live provider quote. It never means a swap
  /// was submitted.
  final bool isLive;

  const SwapQuote({
    required this.provider,
    required this.fromSymbol,
    required this.toSymbol,
    required this.inputAmount,
    required this.estimatedOutput,
    required this.platformFeePct,
    required this.platformFeeAmount,
    required this.estimatedTime,
    required this.routeDescription,
    required this.isLive,
  });

  String get providerLabel {
    switch (provider) {
      case SwapProvider.lifi:
        return 'LI.FI';
      case SwapProvider.changeNow:
        return 'ChangeNOW';
      case SwapProvider.equinoxDex:
        return 'Equinox DEX';
      case SwapProvider.preview:
        return 'Preview only';
    }
  }
}

/// Multi-provider swap aggregator supporting LI.FI, ChangeNOW, and Equinox AMM
class SwapAggregatorService {
  // ---- Configurable Constants ----
  static const double platformFeePct = 0.0035; // 0.35%
  static const double crossChainBuilderFeePct = 0.0010; // 0.10%
  static const double crossChainProtocolFeePct = 0.0005; // 0.05%
  static const double crossChainTotalFeePct =
      crossChainBuilderFeePct + crossChainProtocolFeePct; // 0.15%
  static const String lifiBaseUrl = 'https://li.quest/v1/quote';
  static const String changeNowBaseUrl =
      'https://api.changenow.io/v2/exchange/estimated-amount';

  /// Set this to your ChangeNOW API key; leave empty for fallback preview mode.
  static const String changeNowApiKey = '';

  /// LI.FI integrator name for fee tracking
  static const String lifiIntegrator = 'equinox-wallet';

  // ---- Popular Coin Registry ----
  static const List<SwapCoin> popularCoins = [
    SwapCoin(symbol: 'EQX', name: 'Equinox (L1)', chainHint: 'EQX'),
    SwapCoin(symbol: 'BTC', name: 'Bitcoin', chainHint: 'BTC'),
    SwapCoin(symbol: 'ETH', name: 'Ethereum', chainHint: 'ETH'),
    SwapCoin(symbol: 'SOL', name: 'Solana', chainHint: 'SOL'),
    SwapCoin(symbol: 'DOT', name: 'Polkadot', chainHint: 'DOT'),
    SwapCoin(symbol: 'TON', name: 'TON (The Open Network)', chainHint: 'TON'),
    SwapCoin(symbol: 'ARB-USDT', name: 'Arbitrum USDT', chainHint: 'ARB'),
    SwapCoin(symbol: 'BNB', name: 'BNB Chain', chainHint: 'BSC'),
    SwapCoin(symbol: 'USDT', name: 'Tether (Ethereum)', chainHint: 'ETH'),
    SwapCoin(symbol: 'USDC', name: 'USD Coin (Ethereum)', chainHint: 'ETH'),
  ];

  // ---- Chain IDs for LI.FI ----
  static const Map<String, int> _lifiChainIds = {
    'ETH': 1,
    'BSC': 56,
    'ARB': 42161,
    'SOL': 1151111081099710, // Solana on LI.FI
  };

  // LI.FI-compatible token addresses (native assets & Arbitrum USDT)
  static const Map<String, String> _lifiTokenAddresses = {
    'ETH': '0x0000000000000000000000000000000000000000',
    'BNB': '0x0000000000000000000000000000000000000000',
    'SOL': '11111111111111111111111111111111',
    'USDT': '0xdAC17F958D2ee523a2206206994597C13D831ec7',
    'USDC': '0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48',
    'ARB-USDT': '0xFd086bC7CD5C481DCC9C85ebE478A1C0b69FCbb9',
  };

  static String chainForSymbol(String symbol) {
    final upper = symbol.trim().toUpperCase();
    switch (upper) {
      case 'EQX':
      case 'TEQX':
        return 'EQX';
      case 'BTC':
        return 'BTC';
      case 'SOL':
        return 'SOL';
      case 'DOT':
      case 'POLKADOT':
        return 'DOT';
      case 'TON':
        return 'TON';
      case 'ARB-USDT':
      case 'ARBUSDT':
      case 'ARB':
        return 'ARB';
      case 'BNB':
        return 'BSC';
      case 'TRX':
        return 'TRX';
      case 'ETH':
      case 'USDT':
      case 'TUSDT':
      case 'USDC':
      case 'TUSDC':
      default:
        return 'ETH';
    }
  }

  static bool isCrossChainSymbolPair(String fromSymbol, String toSymbol) =>
      chainForSymbol(fromSymbol) != chainForSymbol(toSymbol);

  static bool isCrossChainPair(SwapCoin from, SwapCoin to) {
    final fromChain = (from.chainHint ?? chainForSymbol(from.symbol)).toUpperCase();
    final toChain = (to.chainHint ?? chainForSymbol(to.symbol)).toUpperCase();
    return fromChain != toChain;
  }

  // ChangeNOW ticker symbols
  static const Set<String> _changeNowCoins = {
    'BTC', 'TRX', 'XRP', 'TON', 'DOT', 'USDT', 'ETH', 'BNB', 'SOL',
  };

  /// Fetches the best available quote for swapping [fromSymbol] → [toSymbol].
  /// Returns a clearly marked reference-price preview if live providers fail.
  /// This method never creates or submits a swap transaction.
  static Future<SwapQuote> getQuote({
    required String fromSymbol,
    required String toSymbol,
    required double amount,
  }) async {
    final from = fromSymbol.toUpperCase();
    final to = toSymbol.toUpperCase();

    // EQX routing is not connected to a live DEX.
    if (from == 'EQX' || to == 'EQX') {
      return _equinoxAmmQuote(from, to, amount);
    }

    // 2. Try LI.FI for EVM & Solana tokens
    if (_isLifiSupported(from) && _isLifiSupported(to)) {
      try {
        final quote = await _fetchLifiQuote(from, to, amount);
        if (quote != null) return quote;
      } catch (_) {
        // Fall through to ChangeNOW or fallback
      }
    }

    // 3. Try ChangeNOW for cross-chain
    if (_changeNowCoins.contains(from) || _changeNowCoins.contains(to)) {
      try {
        final quote = await _fetchChangeNowQuote(from, to, amount);
        if (quote != null) return quote;
      } catch (_) {
        // Fall through to fallback
      }
    }

    // 4. Preview only; this rate is based on stale reference prices.
    return _fallbackQuote(from, to, amount);
  }

  /// POS Payment Quote: calculates exactly how much of [payCoin] the customer
  /// needs to send so that the merchant receives exactly [merchantUsdtAmount]
  /// USDT. The result is a quote/preview only, not a payment instruction.
  ///
  /// If [payCoin] is already USDT, returns a direct-transfer preview. Otherwise
  /// it may use reference prices when no live quote is available.
  static Future<SwapQuote> getPosPaymentQuote({
    required String payCoin,
    required double merchantUsdtAmount,
  }) async {
    final coin = payCoin.toUpperCase();

    // ── Direct USDT transfer — no swap needed ──
    if (coin == 'USDT') {
      return SwapQuote(
        provider: SwapProvider.preview,
        fromSymbol: 'USDT',
        toSymbol: 'USDT',
        inputAmount: merchantUsdtAmount,
        estimatedOutput: merchantUsdtAmount,
        platformFeePct: 0.0,
        platformFeeAmount: 0.0,
        estimatedTime: '~5s',
        routeDescription: 'Direct USDT transfer preview — not submitted',
        isLive: false,
      );
    }

    // ── POS fee is 0.35% ──
    const double posFeePct = 0.0035; // 0.35%

    // Try to get a live rate for 1 unit of payCoin → USDT
    double ratePerUnit; // how many USDT 1 unit of payCoin buys
    bool isLiveRate = false;
    SwapProvider routeProvider = SwapProvider.preview;

    try {
      final unitQuote = await getQuote(
        fromSymbol: coin,
        toSymbol: 'USDT',
        amount: 1.0,
      );
      // estimatedOutput already accounts for the standard platform fee
      // inside getQuote, so back it out to get the raw market rate.
      ratePerUnit = unitQuote.estimatedOutput / (1 - platformFeePct);
      isLiveRate = unitQuote.isLive;
      routeProvider = unitQuote.provider;
    } catch (_) {
      // Fallback to reference prices
      final coinPrice = _referencePrices[coin];
      if (coinPrice == null || coinPrice <= 0) {
        return SwapQuote(
          provider: SwapProvider.preview,
          fromSymbol: coin,
          toSymbol: 'USDT',
          inputAmount: 0,
          estimatedOutput: merchantUsdtAmount,
          platformFeePct: posFeePct * 100,
          platformFeeAmount: 0,
          estimatedTime: 'Unavailable',
          routeDescription: 'Unable to quote $coin → USDT',
          isLive: false,
        );
      }
      ratePerUnit = coinPrice;
      isLiveRate = false;
    }

    // Calculate customer input so merchant nets exactly merchantUsdtAmount.
    final double inputBeforeFee = merchantUsdtAmount / ratePerUnit;
    final double feeAmount = inputBeforeFee * posFeePct;
    final double inputWithFee = inputBeforeFee + feeAmount;

    return SwapQuote(
      provider: routeProvider,
      fromSymbol: coin,
      toSymbol: 'USDT',
      inputAmount: inputWithFee,
      estimatedOutput: merchantUsdtAmount,
      platformFeePct: posFeePct * 100, // 0.35
      platformFeeAmount: feeAmount,
      estimatedTime: 'Unavailable',
      routeDescription: isLiveRate
          ? 'POS quote: $coin → USDT (live rate; not submitted)'
          : 'POS estimate: $coin → USDT (reference rate; not submitted)',
      isLive: isLiveRate,
    );
  }

  // ---- LI.FI Integration ----
  static bool _isLifiSupported(String symbol) {
    return _lifiTokenAddresses.containsKey(symbol);
  }

  static int _chainIdFor(String symbol) {
    if (symbol == 'BNB') return _lifiChainIds['BSC']!;
    if (symbol == 'SOL') return _lifiChainIds['SOL']!;
    if (symbol == 'ARB-USDT') return _lifiChainIds['ARB']!;
    return _lifiChainIds['ETH']!;
  }

  static Future<SwapQuote?> _fetchLifiQuote(
    String from,
    String to,
    double amount,
  ) async {
    final fromChain = _chainIdFor(from);
    final toChain = _chainIdFor(to);
    final fromToken = _lifiTokenAddresses[from]!;
    final toToken = _lifiTokenAddresses[to]!;

    // Convert amount to smallest unit (18 decimals for native, 6 for stables)
    final decimals =
        (from == 'USDT' || from == 'USDC' || from == 'ARB-USDT') ? 6 : 18;
    final rawAmount = BigInt.from(amount * _pow10(decimals));

    final uri = Uri.parse(lifiBaseUrl).replace(queryParameters: {
      'fromChain': fromChain.toString(),
      'toChain': toChain.toString(),
      'fromToken': fromToken,
      'toToken': toToken,
      'fromAmount': rawAmount.toString(),
      'integrator': lifiIntegrator,
      'fee': platformFeePct.toString(),
    });

    final res = await http.get(uri).timeout(const Duration(seconds: 8));
    if (res.statusCode != 200) return null;

    final data = jsonDecode(res.body) as Map<String, dynamic>;
    final estimate = data['estimate'] as Map<String, dynamic>?;
    if (estimate == null) return null;

    final toAmountRaw = estimate['toAmount']?.toString() ?? '0';
    final toDecimals =
        (to == 'USDT' || to == 'USDC' || to == 'ARB-USDT') ? 6 : 18;
    final toAmount =
        BigInt.parse(toAmountRaw) / BigInt.from(_pow10(toDecimals));
    final execTime =
        estimate['executionDuration']?.toString() ?? '30';
    final feeAmount = amount * platformFeePct;
    return SwapQuote(
      provider: SwapProvider.lifi,
      fromSymbol: from,
      toSymbol: to,
      inputAmount: amount,
      estimatedOutput: toAmount.toDouble(),
      platformFeePct: platformFeePct * 100,
      platformFeeAmount: feeAmount,
      estimatedTime: '~${execTime}s',
      routeDescription:
          data['toolDetails']?['name']?.toString() ?? 'LI.FI Best Route',
      isLive: true,
    );
  }

  // ---- ChangeNOW Integration ----
  static Future<SwapQuote?> _fetchChangeNowQuote(
    String from,
    String to,
    double amount,
  ) async {
    if (changeNowApiKey.isEmpty) return null; // No key → skip to fallback

    final uri = Uri.parse(changeNowBaseUrl).replace(queryParameters: {
      'fromCurrency': from.toLowerCase(),
      'toCurrency': to.toLowerCase(),
      'fromAmount': amount.toString(),
      'fromNetwork': from.toLowerCase(),
      'toNetwork': to.toLowerCase(),
      'flow': 'standard',
      'type': 'direct',
    });

    final res = await http.get(uri, headers: {
      'x-changenow-api-key': changeNowApiKey,
    }).timeout(const Duration(seconds: 8));

    if (res.statusCode != 200) return null;

    final data = jsonDecode(res.body) as Map<String, dynamic>;
    final toAmount =
        double.tryParse(data['toAmount']?.toString() ?? '0') ?? 0.0;
    if (toAmount <= 0) return null;

    return SwapQuote(
      provider: SwapProvider.changeNow,
      fromSymbol: from,
      toSymbol: to,
      inputAmount: amount,
      estimatedOutput: toAmount,
      platformFeePct: 0,
      platformFeeAmount: 0,
      estimatedTime: 'Unavailable',
      routeDescription: 'ChangeNOW rate estimate',
      isLive: true,
    );
  }

  // ---- Equinox reference-price preview (no connected DEX) ----
  static SwapQuote _equinoxAmmQuote(String from, String to, double amount) {
    // Illustrative reference prices only; these are not live market data.
    const eqxUsd = 0.015;
    final prices = _referencePrices;
    final pairedPrice = prices[from == 'EQX' ? to : from];
    if (pairedPrice == null || pairedPrice <= 0) {
      return SwapQuote(
        provider: SwapProvider.preview,
        fromSymbol: from,
        toSymbol: to,
        inputAmount: amount,
        estimatedOutput: 0,
        platformFeePct: 0,
        platformFeeAmount: 0,
        estimatedTime: 'Unavailable',
        routeDescription: 'No reference price available — preview only',
        isLive: false,
      );
    }

    double output;
    if (from == 'EQX') {
      output = (amount * eqxUsd) / pairedPrice;
    } else {
      output = (amount * pairedPrice) / eqxUsd;
    }

    final crossChain = isCrossChainSymbolPair(from, to);
    final effectiveFeePct =
        crossChain ? crossChainTotalFeePct : platformFeePct;
    final fee = amount * effectiveFeePct;
    final netOutput = output * (1 - effectiveFeePct);

    return SwapQuote(
      provider: SwapProvider.preview,
      fromSymbol: from,
      toSymbol: to,
      inputAmount: amount,
      estimatedOutput: netOutput,
      platformFeePct: effectiveFeePct * 100,
      platformFeeAmount: fee,
      estimatedTime: crossChain ? '~15s' : 'Unavailable',
      routeDescription: crossChain
          ? 'Cross-Chain Intent Route (${chainForSymbol(from)} → ${chainForSymbol(to)}) • not a live DEX quote'
          : 'Reference-price estimate (not a live DEX quote)',
      isLive: false,
    );
  }

  // ---- Fallback reference-price preview ----
  static SwapQuote _fallbackQuote(String from, String to, double amount) {
    final prices = _referencePrices;
    final fromPrice = prices[from];
    final toPrice = prices[to];
    if (fromPrice == null || toPrice == null || fromPrice <= 0 || toPrice <= 0) {
      return SwapQuote(
        provider: SwapProvider.preview,
        fromSymbol: from,
        toSymbol: to,
        inputAmount: amount,
        estimatedOutput: 0,
        platformFeePct: 0,
        platformFeeAmount: 0,
        estimatedTime: 'Unavailable',
        routeDescription: 'No live quote available — preview only',
        isLive: false,
      );
    }
    final crossChain = isCrossChainSymbolPair(from, to);
    final effectiveFeePct =
        crossChain ? crossChainTotalFeePct : platformFeePct;
    final rawOutput = (amount * fromPrice) / toPrice;
    final fee = amount * effectiveFeePct;
    final netOutput = rawOutput * (1 - effectiveFeePct);

    return SwapQuote(
      provider: SwapProvider.preview,
      fromSymbol: from,
      toSymbol: to,
      inputAmount: amount,
      estimatedOutput: netOutput,
      platformFeePct: effectiveFeePct * 100,
      platformFeeAmount: fee,
      estimatedTime: crossChain ? '~15s' : 'Unavailable',
      routeDescription: crossChain
          ? 'Cross-Chain Intent Route (${chainForSymbol(from)} → ${chainForSymbol(to)}) • preview only'
          : 'Reference-price preview — not a live quote',
      isLive: false,
    );
  }

  // Illustrative values only. All rates derived from this table are preview-only.
  // Stale illustrative values: never use these as current prices or execution
  // inputs. All quotes derived from them are marked preview-only.
  static const Map<String, double> _referencePrices = {
    'BTC': 97000.0,
    'ETH': 3400.0,
    'SOL': 240.0,
    'BNB': 650.0,
    'USDT': 1.0,
    'USDC': 1.0,
    'ARB-USDT': 1.0,
    'TRX': 0.26,
    'XRP': 2.40,
    'DOT': 7.20,
    'TON': 6.50,
    'EQX': 0.015,
  };

  static int _pow10(int exp) {
    int result = 1;
    for (int i = 0; i < exp; i++) {
      result *= 10;
    }
    return result;
  }
}
