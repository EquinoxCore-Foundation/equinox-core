import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import 'canonical_asset_registry.dart';
import 'equinox_rpc_service.dart';

/// Supported display currencies in the Dashboard Hero Balance Card.
enum FiatDisplayCurrency {
  usd,
  inr,
  eqx,
}

/// Supported timeframes in the Portfolio & PnL Analytics screen.
enum PortfolioTimeframe {
  d1,
  d7,
  d30,
  d90,
  all,
}

extension PortfolioTimeframeX on PortfolioTimeframe {
  String get label {
    switch (this) {
      case PortfolioTimeframe.d1:
        return '1D';
      case PortfolioTimeframe.d7:
        return '7D';
      case PortfolioTimeframe.d30:
        return '30D';
      case PortfolioTimeframe.d90:
        return '90D';
      case PortfolioTimeframe.all:
        return 'ALL';
    }
  }

  int get sampleCount {
    switch (this) {
      case PortfolioTimeframe.d1:
        return 24;
      case PortfolioTimeframe.d7:
        return 28;
      case PortfolioTimeframe.d30:
        return 30;
      case PortfolioTimeframe.d90:
        return 36;
      case PortfolioTimeframe.all:
        return 42;
    }
  }
}

/// Bucket classification for Portfolio holdings tabs.
enum PortfolioBucket {
  spot,
  lp,
  timelock,
}

extension PortfolioBucketX on PortfolioBucket {
  String get label {
    switch (this) {
      case PortfolioBucket.spot:
        return 'Spot';
      case PortfolioBucket.lp:
        return 'LP';
      case PortfolioBucket.timelock:
        return 'Timelock';
    }
  }
}

@immutable
class PortfolioPosition {
  const PortfolioPosition({
    required this.asset,
    required this.quantity,
    required this.avgCostUsd,
    required this.currentPriceUsd,
    required this.change24hPct,
    this.bucket = PortfolioBucket.spot,
    this.protocolLabel,
    this.unlockInfo,
  });

  final CanonicalAssetSpec asset;
  final double quantity;
  final double avgCostUsd;
  final double currentPriceUsd;
  final double change24hPct;
  final PortfolioBucket bucket;
  final String? protocolLabel;
  final String? unlockInfo;

  double get marketValueUsd => quantity * currentPriceUsd;
  double get costBasisUsd => quantity * avgCostUsd;
  double get unrealizedPnlUsd => marketValueUsd - costBasisUsd;

  double get unrealizedPnlPct {
    if (costBasisUsd <= 0) return 0.0;
    return (unrealizedPnlUsd / costBasisUsd) * 100.0;
  }

  double get change24hUsd {
    final prevUnitPrice = change24hPct <= -99.9
        ? currentPriceUsd
        : currentPriceUsd / (1.0 + (change24hPct / 100.0));
    return (currentPriceUsd - prevUnitPrice) * quantity;
  }
}

@immutable
class AssetAllocationSlice {
  const AssetAllocationSlice({
    required this.asset,
    required this.valueUsd,
    required this.percentage,
  });

  final CanonicalAssetSpec asset;
  final double valueUsd;
  final double percentage;
}

@immutable
class EquityCurvePoint {
  const EquityCurvePoint({
    required this.index,
    required this.label,
    required this.valueUsd,
    required this.pnlUsd,
    required this.pnlPct,
  });

  final int index;
  final String label;
  final double valueUsd;
  final double pnlUsd;
  final double pnlPct;
}

@immutable
class HeroBalanceSummary {
  const HeroBalanceSummary({
    required this.totalUsd,
    required this.availableUsd,
    required this.lockedLpUsd,
    required this.pnl24hUsd,
    required this.pnl24hPct,
    required this.eqxAvailableAtomic,
    required this.eqxLockedAtomic,
    required this.isTestnet,
    required this.eqxSymbol,
  });

  final double totalUsd;
  final double availableUsd;
  final double lockedLpUsd;
  final double pnl24hUsd;
  final double pnl24hPct;
  final BigInt eqxAvailableAtomic;
  final BigInt eqxLockedAtomic;
  final bool isTestnet;
  final String eqxSymbol;

  BigInt get eqxTotalAtomic => eqxAvailableAtomic + eqxLockedAtomic;

  String formattedDualEqx({bool hidden = false}) {
    if (hidden) return '••••••';
    return EquinoxRpcService.formatDualEqxEqi(
      eqxTotalAtomic,
      isTestnet: isTestnet,
      coinSymbol: eqxSymbol,
    );
  }
}

@immutable
class PortfolioAnalyticsSnapshot {
  const PortfolioAnalyticsSnapshot({
    required this.timeframe,
    required this.positions,
    required this.totalValueUsd,
    required this.totalCostBasisUsd,
    required this.netPnlUsd,
    required this.netPnlPct,
    required this.allocations,
    required this.bestPerformer,
    required this.worstPerformer,
    required this.equityCurve,
  });

  final PortfolioTimeframe timeframe;
  final List<PortfolioPosition> positions;
  final double totalValueUsd;
  final double totalCostBasisUsd;
  final double netPnlUsd;
  final double netPnlPct;
  final List<AssetAllocationSlice> allocations;
  final PortfolioPosition? bestPerformer;
  final PortfolioPosition? worstPerformer;
  final List<EquityCurvePoint> equityCurve;
}

/// Pure Dart calculator for Fiat/INR/EQX formatting, PnL %, Allocation, and
/// interactive equity curves.
class PortfolioAnalyticsService {
  PortfolioAnalyticsService._();

  static const double usdToInrRate = 84.50;
  static const double defaultEqxUsdPrice = 0.015;

  /// Converts a USD amount into [currency].
  static double convertFromUsd(
    double usdAmount,
    FiatDisplayCurrency currency, {
    double eqxPriceUsd = defaultEqxUsdPrice,
  }) {
    switch (currency) {
      case FiatDisplayCurrency.usd:
        return usdAmount;
      case FiatDisplayCurrency.inr:
        return usdAmount * usdToInrRate;
      case FiatDisplayCurrency.eqx:
        final safePrice = eqxPriceUsd > 0 ? eqxPriceUsd : defaultEqxUsdPrice;
        return usdAmount / safePrice;
    }
  }

  /// Formats a USD amount in [currency] with Privacy Eye support.
  static String formatCurrencyFromUsd(
    double usdAmount,
    FiatDisplayCurrency currency, {
    bool hidden = false,
    double eqxPriceUsd = defaultEqxUsdPrice,
    String eqxTicker = 'EQX',
  }) {
    if (hidden) return '••••••';
    final converted = convertFromUsd(
      usdAmount,
      currency,
      eqxPriceUsd: eqxPriceUsd,
    );
    switch (currency) {
      case FiatDisplayCurrency.usd:
        return '\$${_formatWithCommas(converted, decimals: 2)}';
      case FiatDisplayCurrency.inr:
        return '₹${_formatWithCommas(converted, decimals: 2)}';
      case FiatDisplayCurrency.eqx:
        return '${_formatWithCommas(converted, decimals: 2)} $eqxTicker';
    }
  }

  static String formatSignedCurrencyFromUsd(
    double usdDelta,
    FiatDisplayCurrency currency, {
    bool hidden = false,
    double eqxPriceUsd = defaultEqxUsdPrice,
    String eqxTicker = 'EQX',
  }) {
    if (hidden) return '••••';
    final sign = usdDelta >= 0 ? '+' : '-';
    final absFormatted = formatCurrencyFromUsd(
      usdDelta.abs(),
      currency,
      eqxPriceUsd: eqxPriceUsd,
      eqxTicker: eqxTicker,
    );
    return '$sign$absFormatted';
  }

  static String _formatWithCommas(double value, {int decimals = 2}) {
    final safe = value.isFinite ? value : 0.0;
    final neg = safe < 0;
    final fixed = safe.abs().toStringAsFixed(decimals);
    final parts = fixed.split('.');
    final intPart = parts[0];
    final buf = StringBuffer();
    if (neg) buf.write('-');
    for (var i = 0; i < intPart.length; i++) {
      if (i > 0 && (intPart.length - i) % 3 == 0) {
        buf.write(',');
      }
      buf.write(intPart[i]);
    }
    if (parts.length > 1) {
      buf.write('.${parts[1]}');
    }
    return buf.toString();
  }

  /// Computes the Hero Balance Card summary from Spot + Locked/LP holdings.
  static HeroBalanceSummary computeHeroSummary({
    required List<PortfolioPosition> positions,
    required BigInt eqxAvailableAtomic,
    required BigInt eqxLockedAtomic,
    required bool isTestnet,
    required String eqxSymbol,
  }) {
    double availableUsd = 0.0;
    double lockedLpUsd = 0.0;
    double pnl24hUsd = 0.0;

    for (final p in positions) {
      if (p.bucket == PortfolioBucket.spot) {
        availableUsd += p.marketValueUsd;
      } else {
        lockedLpUsd += p.marketValueUsd;
      }
      pnl24hUsd += p.change24hUsd;
    }

    final totalUsd = availableUsd + lockedLpUsd;
    final prevTotal = totalUsd - pnl24hUsd;
    final pnl24hPct = prevTotal > 0 ? (pnl24hUsd / prevTotal) * 100.0 : 0.0;

    return HeroBalanceSummary(
      totalUsd: totalUsd,
      availableUsd: availableUsd,
      lockedLpUsd: lockedLpUsd,
      pnl24hUsd: pnl24hUsd,
      pnl24hPct: pnl24hPct,
      eqxAvailableAtomic: eqxAvailableAtomic,
      eqxLockedAtomic: eqxLockedAtomic,
      isTestnet: isTestnet,
      eqxSymbol: eqxSymbol,
    );
  }

  /// Computes full portfolio PnL, allocation slices, best/worst performers,
  /// and timeframe equity curve from [positions].
  static PortfolioAnalyticsSnapshot analyze({
    required List<PortfolioPosition> positions,
    required PortfolioTimeframe timeframe,
  }) {
    double totalValue = 0.0;
    double totalCost = 0.0;
    for (final p in positions) {
      totalValue += p.marketValueUsd;
      totalCost += p.costBasisUsd;
    }

    final netPnlUsd = totalValue - totalCost;
    final netPnlPct = totalCost > 0 ? (netPnlUsd / totalCost) * 100.0 : 0.0;

    // Group allocations by asset symbol/id so Spot + LP of same asset aggregate cleanly.
    final groupedValue = <String, ({CanonicalAssetSpec spec, double val})>{};
    for (final p in positions) {
      if (p.marketValueUsd <= 0) continue;
      final key = p.asset.symbol;
      final existing = groupedValue[key];
      if (existing == null) {
        groupedValue[key] = (spec: p.asset, val: p.marketValueUsd);
      } else {
        groupedValue[key] = (
          spec: existing.spec,
          val: existing.val + p.marketValueUsd,
        );
      }
    }

    final allocations = groupedValue.values
        .map(
          (entry) => AssetAllocationSlice(
            asset: entry.spec,
            valueUsd: entry.val,
            percentage: totalValue > 0 ? (entry.val / totalValue) * 100.0 : 0.0,
          ),
        )
        .toList()
      ..sort((a, b) => b.valueUsd.compareTo(a.valueUsd));

    final activePositions = positions
        .where((p) => p.quantity > 0 && p.costBasisUsd > 0)
        .toList();
    PortfolioPosition? best;
    PortfolioPosition? worst;
    if (activePositions.isNotEmpty) {
      activePositions.sort(
        (a, b) => b.unrealizedPnlPct.compareTo(a.unrealizedPnlPct),
      );
      best = activePositions.first;
      worst = activePositions.last;
    }

    final curve = buildEquityCurve(
      currentTotalUsd: totalValue,
      totalCostBasisUsd: totalCost,
      timeframe: timeframe,
    );

    return PortfolioAnalyticsSnapshot(
      timeframe: timeframe,
      positions: List<PortfolioPosition>.unmodifiable(positions),
      totalValueUsd: totalValue,
      totalCostBasisUsd: totalCost,
      netPnlUsd: netPnlUsd,
      netPnlPct: netPnlPct,
      allocations: List<AssetAllocationSlice>.unmodifiable(allocations),
      bestPerformer: best,
      worstPerformer: worst,
      equityCurve: List<EquityCurvePoint>.unmodifiable(curve),
    );
  }

  /// Generates a deterministic, smooth equity curve ending at [currentTotalUsd]
  /// for interactive hover/touch inspection across timeframes.
  static List<EquityCurvePoint> buildEquityCurve({
    required double currentTotalUsd,
    required double totalCostBasisUsd,
    required PortfolioTimeframe timeframe,
  }) {
    final count = timeframe.sampleCount;
    final baseline = totalCostBasisUsd > 0
        ? totalCostBasisUsd
        : (currentTotalUsd > 0 ? currentTotalUsd * 0.94 : 0.0);

    // Horizon factor scales how close the start of the window is to cost basis.
    final startBlend = switch (timeframe) {
      PortfolioTimeframe.d1 => 0.97,
      PortfolioTimeframe.d7 => 0.88,
      PortfolioTimeframe.d30 => 0.65,
      PortfolioTimeframe.d90 => 0.35,
      PortfolioTimeframe.all => 0.0,
    };

    final startValue = baseline + ((currentTotalUsd - baseline) * startBlend);
    final points = <EquityCurvePoint>[];
    for (var i = 0; i < count; i++) {
      final t = count <= 1 ? 1.0 : i / (count - 1);
      final eased = t * t * (3 - 2 * t);
      final waveScale = i == 0 || i == count - 1
          ? 0.0
          : math.sin(t * math.pi * 3.5) * 0.014;
      final value = math.max(
        0.0,
        (startValue + ((currentTotalUsd - startValue) * eased)) *
            (1.0 + waveScale),
      );
      final pnlUsd = value - baseline;
      final pnlPct = baseline > 0 ? (pnlUsd / baseline) * 100.0 : 0.0;
      points.add(
        EquityCurvePoint(
          index: i,
          label: _pointLabel(timeframe, i, count),
          valueUsd: i == count - 1 ? currentTotalUsd : value,
          pnlUsd: i == count - 1 ? (currentTotalUsd - baseline) : pnlUsd,
          pnlPct: i == count - 1 && baseline > 0
              ? ((currentTotalUsd - baseline) / baseline) * 100.0
              : pnlPct,
        ),
      );
    }
    return points;
  }

  static String _pointLabel(PortfolioTimeframe tf, int index, int total) {
    if (index == total - 1) return 'Now';
    switch (tf) {
      case PortfolioTimeframe.d1:
        return '${index}h';
      case PortfolioTimeframe.d7:
        final day = (index ~/ 4) + 1;
        return 'D$day';
      case PortfolioTimeframe.d30:
        return 'Day ${index + 1}';
      case PortfolioTimeframe.d90:
        return 'W${(index ~/ 3) + 1}';
      case PortfolioTimeframe.all:
        return 'M${(index ~/ 3) + 1}';
    }
  }
}
