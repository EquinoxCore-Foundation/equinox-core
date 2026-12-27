import 'package:flutter/material.dart';

/// Canonical asset and network metadata used across Dashboard, All Coins,
/// Receive, Swap, and Portfolio Analytics so every asset renders a single
/// consistent identity (e.g. "Polkadot (DOT)", "Polkadot Network", "DOT / USDT").
@immutable
class CanonicalAssetSpec {
  const CanonicalAssetSpec({
    required this.id,
    required this.symbol,
    required this.displayName,
    required this.nativeNetwork,
    required this.defaultBase,
    required this.defaultQuote,
    required this.chainBadge,
    required this.networkGroup,
    required this.accentColor,
    required this.referencePriceUsd,
    this.default24hChangePct = 0.0,
    this.isNativeCoin = true,
  });

  final String id;
  final String symbol;
  final String displayName;
  final String nativeNetwork;
  final String defaultBase;
  final String defaultQuote;
  final String chainBadge;
  final String networkGroup;
  final Color accentColor;
  final double referencePriceUsd;
  final double default24hChangePct;
  final bool isNativeCoin;

  /// Canonical title e.g. `"Polkadot (DOT)"`.
  String titleWithSymbol([String? activeSymbol]) {
    final sym = (activeSymbol == null || activeSymbol.trim().isEmpty)
        ? symbol
        : activeSymbol.trim();
    return '$displayName ($sym)';
  }

  /// Canonical pair string e.g. `"DOT / USDT"`.
  String get defaultPair => '$defaultBase / $defaultQuote';
}

/// Filter chip definition for the horizontal network filter strip.
@immutable
class NetworkFilterChipSpec {
  const NetworkFilterChipSpec({
    required this.keyId,
    required this.label,
    required this.group,
  });

  /// Preserves existing test keys (`dashboard-chain-filter-$keyId`).
  final String keyId;
  final String label;
  final String group;
}

/// Single authoritative source of truth for asset naming, chain badges,
/// native networks, and default trading pairs.
class CanonicalAssetRegistry {
  CanonicalAssetRegistry._();

  static const List<NetworkFilterChipSpec> networkFilterChips = [
    NetworkFilterChipSpec(
      keyId: 'All Chains',
      label: 'All Networks',
      group: 'All',
    ),
    NetworkFilterChipSpec(
      keyId: 'Equinox',
      label: 'Equinox',
      group: 'Equinox',
    ),
    NetworkFilterChipSpec(
      keyId: 'Bitcoin',
      label: 'Bitcoin',
      group: 'Bitcoin',
    ),
    NetworkFilterChipSpec(
      keyId: 'Ethereum',
      label: 'Ethereum',
      group: 'Ethereum',
    ),
    NetworkFilterChipSpec(
      keyId: 'Solana',
      label: 'Solana',
      group: 'Solana',
    ),
    NetworkFilterChipSpec(
      keyId: 'Polkadot',
      label: 'Polkadot',
      group: 'Polkadot',
    ),
    NetworkFilterChipSpec(
      keyId: 'Arbitrum',
      label: 'Arbitrum',
      group: 'Arbitrum',
    ),
    NetworkFilterChipSpec(
      keyId: 'TON',
      label: 'TON',
      group: 'TON',
    ),
  ];

  static const CanonicalAssetSpec equinox = CanonicalAssetSpec(
    id: 'Equinox:EQX',
    symbol: 'EQX',
    displayName: 'Equinox',
    nativeNetwork: 'Equinox Network',
    defaultBase: 'EQX',
    defaultQuote: 'USDT',
    chainBadge: 'Equinox',
    networkGroup: 'Equinox',
    accentColor: Color(0xFFF5B731),
    referencePriceUsd: 0.015,
    default24hChangePct: 4.18,
  );

  static const CanonicalAssetSpec bitcoin = CanonicalAssetSpec(
    id: 'Bitcoin:BTC',
    symbol: 'BTC',
    displayName: 'Bitcoin',
    nativeNetwork: 'Bitcoin Mainnet',
    defaultBase: 'BTC',
    defaultQuote: 'USDT',
    chainBadge: 'Bitcoin',
    networkGroup: 'Bitcoin',
    accentColor: Color(0xFFF7931A),
    referencePriceUsd: 97000.0,
    default24hChangePct: 2.34,
  );

  static const CanonicalAssetSpec ethereum = CanonicalAssetSpec(
    id: 'Ethereum:ETH',
    symbol: 'ETH',
    displayName: 'Ethereum',
    nativeNetwork: 'Ethereum Mainnet',
    defaultBase: 'ETH',
    defaultQuote: 'USDT',
    chainBadge: 'Ethereum',
    networkGroup: 'Ethereum',
    accentColor: Color(0xFF627EEA),
    referencePriceUsd: 3400.0,
    default24hChangePct: 1.72,
  );

  static const CanonicalAssetSpec solana = CanonicalAssetSpec(
    id: 'Solana:SOL',
    symbol: 'SOL',
    displayName: 'Solana',
    nativeNetwork: 'Solana Mainnet',
    defaultBase: 'SOL',
    defaultQuote: 'USDT',
    chainBadge: 'Solana',
    networkGroup: 'Solana',
    accentColor: Color(0xFF14F195),
    referencePriceUsd: 240.0,
    default24hChangePct: 3.45,
  );

  static const CanonicalAssetSpec polkadot = CanonicalAssetSpec(
    id: 'Polkadot:DOT',
    symbol: 'DOT',
    displayName: 'Polkadot',
    nativeNetwork: 'Polkadot Network',
    defaultBase: 'DOT',
    defaultQuote: 'USDT',
    chainBadge: 'Polkadot',
    networkGroup: 'Polkadot',
    accentColor: Color(0xFFE6007A),
    referencePriceUsd: 7.20,
    default24hChangePct: 2.86,
  );

  static const CanonicalAssetSpec ton = CanonicalAssetSpec(
    id: 'TON:TON',
    symbol: 'TON',
    displayName: 'TON',
    nativeNetwork: 'TON Network',
    defaultBase: 'TON',
    defaultQuote: 'USDT',
    chainBadge: 'TON',
    networkGroup: 'TON',
    accentColor: Color(0xFF0098EA),
    referencePriceUsd: 6.50,
    default24hChangePct: 1.15,
  );

  static const CanonicalAssetSpec bnb = CanonicalAssetSpec(
    id: 'BNB Smart Chain:BNB',
    symbol: 'BNB',
    displayName: 'BNB',
    nativeNetwork: 'BNB Smart Chain',
    defaultBase: 'BNB',
    defaultQuote: 'USDT',
    chainBadge: 'BSC',
    networkGroup: 'BSC',
    accentColor: Color(0xFFF3BA2F),
    referencePriceUsd: 650.0,
    default24hChangePct: 0.94,
  );

  static const CanonicalAssetSpec polygon = CanonicalAssetSpec(
    id: 'Polygon:POL',
    symbol: 'POL',
    displayName: 'Polygon',
    nativeNetwork: 'Polygon PoS',
    defaultBase: 'POL',
    defaultQuote: 'USDT',
    chainBadge: 'Polygon',
    networkGroup: 'Polygon',
    accentColor: Color(0xFF8B5CF6),
    referencePriceUsd: 0.52,
    default24hChangePct: -0.65,
  );

  static const CanonicalAssetSpec arbitrumEth = CanonicalAssetSpec(
    id: 'Arbitrum One:ETH',
    symbol: 'ETH',
    displayName: 'Ethereum',
    nativeNetwork: 'Arbitrum One',
    defaultBase: 'ETH',
    defaultQuote: 'USDT',
    chainBadge: 'Arbitrum',
    networkGroup: 'Arbitrum',
    accentColor: Color(0xFF28A0F0),
    referencePriceUsd: 3400.0,
    default24hChangePct: 1.72,
  );

  static const CanonicalAssetSpec baseEth = CanonicalAssetSpec(
    id: 'Base:ETH',
    symbol: 'ETH',
    displayName: 'Ethereum',
    nativeNetwork: 'Base Mainnet',
    defaultBase: 'ETH',
    defaultQuote: 'USDT',
    chainBadge: 'Base',
    networkGroup: 'Ethereum',
    accentColor: Color(0xFF0052FF),
    referencePriceUsd: 3400.0,
    default24hChangePct: 1.72,
  );

  static const CanonicalAssetSpec optimismEth = CanonicalAssetSpec(
    id: 'Optimism:ETH',
    symbol: 'ETH',
    displayName: 'Ethereum',
    nativeNetwork: 'Optimism',
    defaultBase: 'ETH',
    defaultQuote: 'USDT',
    chainBadge: 'Optimism',
    networkGroup: 'Ethereum',
    accentColor: Color(0xFFFF0420),
    referencePriceUsd: 3400.0,
    default24hChangePct: 1.72,
  );

  static const CanonicalAssetSpec avalanche = CanonicalAssetSpec(
    id: 'Avalanche C-Chain:AVAX',
    symbol: 'AVAX',
    displayName: 'Avalanche',
    nativeNetwork: 'Avalanche C-Chain',
    defaultBase: 'AVAX',
    defaultQuote: 'USDT',
    chainBadge: 'Avalanche',
    networkGroup: 'Avalanche',
    accentColor: Color(0xFFE84142),
    referencePriceUsd: 38.50,
    default24hChangePct: -1.12,
  );

  static const CanonicalAssetSpec arbitrumUsdt = CanonicalAssetSpec(
    id: 'Arbitrum One USDT:USDT',
    symbol: 'ARB-USDT',
    displayName: 'Tether USD',
    nativeNetwork: 'Arbitrum One',
    defaultBase: 'ARB-USDT',
    defaultQuote: 'EQX',
    chainBadge: 'Arbitrum',
    networkGroup: 'Arbitrum',
    accentColor: Color(0xFF26A17B),
    referencePriceUsd: 1.0,
    default24hChangePct: 0.01,
    isNativeCoin: false,
  );

  static const CanonicalAssetSpec bscUsdt = CanonicalAssetSpec(
    id: 'BNB Smart Chain USDT:USDT',
    symbol: 'USDT',
    displayName: 'Tether USD',
    nativeNetwork: 'BNB Smart Chain',
    defaultBase: 'USDT',
    defaultQuote: 'USD',
    chainBadge: 'BSC',
    networkGroup: 'BSC',
    accentColor: Color(0xFF26A17B),
    referencePriceUsd: 1.0,
    default24hChangePct: 0.0,
    isNativeCoin: false,
  );

  static const CanonicalAssetSpec polygonUsdt = CanonicalAssetSpec(
    id: 'Polygon USDT:USDT',
    symbol: 'USDT',
    displayName: 'Tether USD',
    nativeNetwork: 'Polygon PoS',
    defaultBase: 'USDT',
    defaultQuote: 'USD',
    chainBadge: 'Polygon',
    networkGroup: 'Polygon',
    accentColor: Color(0xFF26A17B),
    referencePriceUsd: 1.0,
    default24hChangePct: 0.0,
    isNativeCoin: false,
  );

  static const CanonicalAssetSpec ethUsdt = CanonicalAssetSpec(
    id: 'Ethereum:USDT',
    symbol: 'USDT',
    displayName: 'Tether USD',
    nativeNetwork: 'Ethereum Mainnet',
    defaultBase: 'USDT',
    defaultQuote: 'USD',
    chainBadge: 'Ethereum',
    networkGroup: 'Ethereum',
    accentColor: Color(0xFF26A17B),
    referencePriceUsd: 1.0,
    default24hChangePct: 0.0,
    isNativeCoin: false,
  );

  static const CanonicalAssetSpec ethUsdc = CanonicalAssetSpec(
    id: 'Ethereum:USDC',
    symbol: 'USDC',
    displayName: 'USD Coin',
    nativeNetwork: 'Ethereum Mainnet',
    defaultBase: 'USDC',
    defaultQuote: 'USDT',
    chainBadge: 'Ethereum',
    networkGroup: 'Ethereum',
    accentColor: Color(0xFF2775CA),
    referencePriceUsd: 1.0,
    default24hChangePct: 0.0,
    isNativeCoin: false,
  );

  static const List<CanonicalAssetSpec> allAssets = [
    equinox,
    bitcoin,
    ethereum,
    solana,
    polkadot,
    ton,
    bnb,
    polygon,
    arbitrumEth,
    baseEth,
    optimismEth,
    avalanche,
    arbitrumUsdt,
    bscUsdt,
    polygonUsdt,
    ethUsdt,
    ethUsdc,
  ];

  /// Resolves any chain name / symbol / legacy label into its canonical spec.
  /// Crucially normalizes any Polkadot alias (`DOT`, `Polkadot`, `Polka`,
  /// `USDT Polka`) to [polkadot] -> `"Polkadot (DOT)"`, `"Polkadot Network"`,
  /// `"DOT / USDT"`.
  static CanonicalAssetSpec resolve({
    String? chainName,
    String? symbol,
    String? query,
  }) {
    final c = (chainName ?? '').trim().toLowerCase();
    final s = (symbol ?? '').trim().toUpperCase();
    final q = (query ?? '').trim().toLowerCase();

    if (s == 'DOT' ||
        c.contains('polkadot') ||
        c.contains('polka') ||
        q.contains('polkadot') ||
        q.contains('polka') ||
        q == 'dot') {
      return polkadot;
    }
    if (s == 'EQX' || s == 'TEQX' || c.contains('equinox')) {
      return equinox;
    }
    if (s == 'BTC' || c == 'bitcoin') {
      return bitcoin;
    }
    if (s == 'SOL' || c == 'solana') {
      return solana;
    }
    if (s == 'TON' || c == 'ton' || c.contains('open network')) {
      return ton;
    }
    if (s == 'ARB-USDT' ||
        (c.contains('arbitrum') && s == 'USDT') ||
        q == 'arbitrum usdt') {
      return arbitrumUsdt;
    }
    if ((c.contains('bnb') || c.contains('bsc')) && s == 'USDT') {
      return bscUsdt;
    }
    if (c.contains('polygon') && s == 'USDT') {
      return polygonUsdt;
    }
    if (s == 'USDT' || s == 'TUSDT') {
      return ethUsdt;
    }
    if (s == 'USDC' || s == 'TUSDC') {
      return ethUsdc;
    }
    if (c.startsWith('arbitrum') || s == 'ARB') {
      return arbitrumEth;
    }
    if (c == 'base' || s == 'BASE') {
      return baseEth;
    }
    if (c.contains('optimism') || s == 'OP') {
      return optimismEth;
    }
    if (c.contains('avalanche') || s == 'AVAX') {
      return avalanche;
    }
    if (c.contains('polygon') || s == 'POL' || s == 'MATIC') {
      return polygon;
    }
    if (c.contains('bnb') || c.contains('bsc') || s == 'BNB') {
      return bnb;
    }
    if (c.contains('ethereum') || s == 'ETH') {
      return ethereum;
    }

    final fallbackSym = s.isNotEmpty ? s : 'ASSET';
    final fallbackNet = chainName?.trim().isNotEmpty == true
        ? chainName!.trim()
        : '$fallbackSym Network';
    return CanonicalAssetSpec(
      id: '$fallbackNet:$fallbackSym',
      symbol: fallbackSym,
      displayName: chainName?.trim().isNotEmpty == true
          ? chainName!.trim()
          : fallbackSym,
      nativeNetwork: fallbackNet,
      defaultBase: fallbackSym,
      defaultQuote: 'USDT',
      chainBadge: fallbackNet,
      networkGroup: fallbackNet,
      accentColor: const Color(0xFF00E599),
      referencePriceUsd: 0.0,
    );
  }

  /// Checks whether a canonical asset matches the active horizontal filter chip.
  static bool matchesFilter({
    required CanonicalAssetSpec spec,
    required String filterKeyOrGroup,
    String? rawChainName,
    String? rawSymbol,
  }) {
    final normalized = filterKeyOrGroup.trim();
    if (normalized.isEmpty ||
        normalized == 'All Chains' ||
        normalized == 'All Networks' ||
        normalized == 'All') {
      return true;
    }
    if (spec.networkGroup.toLowerCase() == normalized.toLowerCase()) {
      return true;
    }
    if (normalized == 'Arbitrum' &&
        (spec.chainBadge == 'Arbitrum' ||
            (rawChainName ?? '').toLowerCase().startsWith('arbitrum'))) {
      return true;
    }
    if (normalized == 'Polkadot' &&
        (spec.symbol == 'DOT' ||
            (rawChainName ?? '').toLowerCase().contains('polkadot'))) {
      return true;
    }
    if (normalized == 'Equinox' &&
        (spec.symbol == 'EQX' ||
            (rawSymbol ?? '').toUpperCase() == 'TEQX' ||
            (rawChainName ?? '').toLowerCase().contains('equinox'))) {
      return true;
    }
    return false;
  }

  /// Filters an asset against a user search string across symbol, display
  /// name, native network, and canonical pair.
  static bool matchesSearch({
    required CanonicalAssetSpec spec,
    required String query,
    String? activeSymbol,
  }) {
    final q = query.trim().toLowerCase();
    if (q.isEmpty) return true;
    final sym = (activeSymbol ?? spec.symbol).toLowerCase();
    return sym.contains(q) ||
        spec.displayName.toLowerCase().contains(q) ||
        spec.nativeNetwork.toLowerCase().contains(q) ||
        spec.chainBadge.toLowerCase().contains(q) ||
        spec.defaultPair.toLowerCase().contains(q);
  }
}
