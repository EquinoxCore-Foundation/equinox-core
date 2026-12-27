import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../services/canonical_asset_registry.dart';
import '../services/portfolio_analytics_service.dart';
import '../services/theme_controller.dart';
import '../theme/equinox_design_tokens.dart';
import '../widgets/equinox_3d_surface.dart';

/// Portfolio & PnL (%) Analytics Screen with timeframe selector (`1D`..`ALL`),
/// interactive equity curve scrubbing, Net PnL (`$` & `%`), Asset Allocation
/// bar, Best/Worst performer cards, per-coin Avg Cost + Unrealized PnL %, and
/// `Spot` / `LP` / `Timelock` sub-tabs.
class PortfolioAnalyticsScreen extends StatefulWidget {
  const PortfolioAnalyticsScreen({
    super.key,
    this.positions,
    this.initialCurrency = FiatDisplayCurrency.usd,
    this.hideBalances = false,
    this.showAppBar = false,
  });

  /// Optional custom holdings (falls back to live/baseline multi-chain snapshot).
  final List<PortfolioPosition>? positions;
  final FiatDisplayCurrency initialCurrency;
  final bool hideBalances;
  final bool showAppBar;

  /// Builds a representative default multi-chain portfolio snapshot across Spot,
  /// LP, and Timelock buckets when no live position override is provided.
  static List<PortfolioPosition> defaultDemoPositions({
    Map<String, double> livePrices = const {},
    bool isTestnet = false,
  }) {
    final eqxPrice = livePrices['EQX'] ?? CanonicalAssetRegistry.equinox.referencePriceUsd;
    final btcPrice = livePrices['BTC'] ?? CanonicalAssetRegistry.bitcoin.referencePriceUsd;
    final ethPrice = livePrices['ETH'] ?? CanonicalAssetRegistry.ethereum.referencePriceUsd;
    final solPrice = livePrices['SOL'] ?? CanonicalAssetRegistry.solana.referencePriceUsd;
    final dotPrice = livePrices['DOT'] ?? CanonicalAssetRegistry.polkadot.referencePriceUsd;

    return [
      PortfolioPosition(
        asset: CanonicalAssetRegistry.bitcoin,
        quantity: 0.085,
        avgCostUsd: 82400.0,
        currentPriceUsd: btcPrice,
        change24hPct: 2.34,
        bucket: PortfolioBucket.spot,
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.ethereum,
        quantity: 1.45,
        avgCostUsd: 2980.0,
        currentPriceUsd: ethPrice,
        change24hPct: 1.72,
        bucket: PortfolioBucket.spot,
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.polkadot,
        quantity: 220.0,
        avgCostUsd: 6.10,
        currentPriceUsd: dotPrice,
        change24hPct: 2.86,
        bucket: PortfolioBucket.spot,
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.solana,
        quantity: 12.0,
        avgCostUsd: 258.0,
        currentPriceUsd: solPrice,
        change24hPct: -1.45,
        bucket: PortfolioBucket.spot,
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.equinox,
        quantity: 42000.0,
        avgCostUsd: 0.011,
        currentPriceUsd: eqxPrice,
        change24hPct: 4.18,
        bucket: PortfolioBucket.spot,
        protocolLabel: isTestnet ? 'Equinox Testnet' : 'Equinox Mainnet',
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.equinox,
        quantity: 25000.0,
        avgCostUsd: 0.012,
        currentPriceUsd: eqxPrice,
        change24hPct: 4.18,
        bucket: PortfolioBucket.lp,
        protocolLabel: 'EQX / USDT AMM Pool (30 bps)',
      ),
      const PortfolioPosition(
        asset: CanonicalAssetRegistry.ethUsdt,
        quantity: 375.0,
        avgCostUsd: 1.0,
        currentPriceUsd: 1.0,
        change24hPct: 0.0,
        bucket: PortfolioBucket.lp,
        protocolLabel: 'EQX / USDT AMM Pool LP',
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.equinox,
        quantity: 60000.0,
        avgCostUsd: 0.010,
        currentPriceUsd: eqxPrice,
        change24hPct: 4.18,
        bucket: PortfolioBucket.timelock,
        protocolLabel: 'Genesis Timelock Vault',
        unlockInfo: 'Unlocks in 14,400 blocks',
      ),
      PortfolioPosition(
        asset: CanonicalAssetRegistry.polkadot,
        quantity: 80.0,
        avgCostUsd: 6.45,
        currentPriceUsd: dotPrice,
        change24hPct: 2.86,
        bucket: PortfolioBucket.timelock,
        protocolLabel: 'DOT Staking Timelock',
        unlockInfo: '28-day unbonding period',
      ),
    ];
  }

  @override
  State<PortfolioAnalyticsScreen> createState() =>
      _PortfolioAnalyticsScreenState();
}

class _PortfolioAnalyticsScreenState extends State<PortfolioAnalyticsScreen> {
  PortfolioTimeframe _timeframe = PortfolioTimeframe.d30;
  PortfolioBucket _activeBucket = PortfolioBucket.spot;
  late FiatDisplayCurrency _currency;
  late bool _hidden;
  int? _scrubIndex;

  @override
  void initState() {
    super.initState();
    _currency = widget.initialCurrency;
    _hidden = widget.hideBalances;
  }

  List<PortfolioPosition> get _allPositions =>
      widget.positions ?? PortfolioAnalyticsScreen.defaultDemoPositions();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    final allPositions = _allPositions;
    final snapshot = PortfolioAnalyticsService.analyze(
      positions: allPositions,
      timeframe: _timeframe,
    );
    final bucketPositions = allPositions
        .where((p) => p.bucket == _activeBucket)
        .toList(growable: false);

    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final activeTokens = ThemeController.designTokensFor(skin);
        final activePalette = ThemeController.paletteFor(skin);
        final body = ColoredBox(
          color: activeTokens.bgCanvas,
          child: LayoutBuilder(
            builder: (context, constraints) {
              final layout = EquinoxPlatformLayout.fromWidth(
                constraints.maxWidth,
                components: activeTokens.components,
              );
              return SingleChildScrollView(
                padding: EdgeInsets.fromLTRB(
                  layout.screenGutter,
                  16,
                  layout.screenGutter,
                  28,
                ),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 960),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        _buildSummaryAndCurveCard(
                          activeTokens,
                          layout,
                          activePalette,
                          snapshot,
                        ),
                        SizedBox(height: layout.bentoGap),
                        _buildAllocationCard(activeTokens, layout, snapshot),
                        SizedBox(height: layout.bentoGap),
                        _buildBestWorstRow(
                          activeTokens,
                          layout,
                          snapshot,
                          constraints.maxWidth < 520,
                        ),
                        SizedBox(height: layout.bentoGap),
                        _buildHoldingsBucketCard(
                          activeTokens,
                          layout,
                          activePalette,
                          allPositions,
                          bucketPositions,
                        ),
                      ],
                    ),
                  ),
                ),
              );
            },
          ),
        );

        final themedChild = widget.showAppBar
            ? Scaffold(
                backgroundColor: activeTokens.bgCanvas,
                appBar: AppBar(
                  backgroundColor: activeTokens.bgCanvas,
                  surfaceTintColor: Colors.transparent,
                  elevation: 0,
                  title: Text(
                    'Portfolio & PnL Analytics',
                    style: activeTokens.typography.titleSmall.copyWith(
                      color: activeTokens.textPrimary,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                  actions: [
                    IconButton(
                      tooltip: _hidden ? 'Show Balances' : 'Hide Balances',
                      onPressed: () => setState(() => _hidden = !_hidden),
                      icon: Icon(
                        _hidden
                            ? Icons.visibility_off_outlined
                            : Icons.visibility_outlined,
                        color: activeTokens.textSecondary,
                        size: 20,
                      ),
                    ),
                  ],
                ),
                body: body,
              )
            : body;

        return Theme(
          data: theme.copyWith(
            extensions: <ThemeExtension<dynamic>>[activeTokens],
          ),
          child: ColoredBox(
            color: activePalette.background,
            child: themedChild,
          ),
        );
      },
    );
  }

  Widget _buildSummaryAndCurveCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
    PortfolioAnalyticsSnapshot snapshot,
  ) {
    final curve = snapshot.equityCurve;
    final activePoint = (_scrubIndex != null &&
            _scrubIndex! >= 0 &&
            _scrubIndex! < curve.length)
        ? curve[_scrubIndex!]
        : (curve.isNotEmpty ? curve.last : null);

    final displayedValueUsd = activePoint?.valueUsd ?? snapshot.totalValueUsd;
    final displayedPnlUsd = activePoint?.pnlUsd ?? snapshot.netPnlUsd;
    final displayedPnlPct = activePoint?.pnlPct ?? snapshot.netPnlPct;
    final isPositive = displayedPnlUsd >= 0;
    final pnlColor =
        isPositive ? tokens.statusSuccessText : tokens.statusDangerText;

    return ArchitecturalGlassCard(
      key: const ValueKey('portfolio-equity-card'),
      radius: layout.heroRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.insights_rounded,
                    color: tokens.accentPrimary,
                    size: 18,
                  ),
                  const SizedBox(width: 8),
                  Text(
                    'Net Portfolio Value',
                    style: tokens.typography.label.copyWith(
                      color: tokens.textSecondary,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(width: 8),
                  GestureDetector(
                    onTap: () => setState(() => _hidden = !_hidden),
                    child: Icon(
                      _hidden
                          ? Icons.visibility_off_outlined
                          : Icons.visibility_outlined,
                      color: tokens.textMuted,
                      size: 16,
                    ),
                  ),
                ],
              ),
              _buildCurrencySelector(tokens),
            ],
          ),
          const SizedBox(height: 12),
          Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 12,
            runSpacing: 8,
            children: [
              Text(
                PortfolioAnalyticsService.formatCurrencyFromUsd(
                  displayedValueUsd,
                  _currency,
                  hidden: _hidden,
                ),
                key: const ValueKey('portfolio-total-value'),
                style: tokens.typography.displayHero.copyWith(
                  color: tokens.textPrimary,
                  fontSize: 30,
                  fontWeight: FontWeight.w800,
                ),
              ),
              Container(
                key: const ValueKey('portfolio-net-pnl-badge'),
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 5,
                ),
                decoration: BoxDecoration(
                  color: pnlColor.withValues(alpha: 0.14),
                  borderRadius: EquinoxRadii.borderPill,
                  border: Border.all(
                    color: pnlColor.withValues(alpha: 0.35),
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Text(
                  _hidden
                      ? '•••• (••••)'
                      : '${PortfolioAnalyticsService.formatSignedCurrencyFromUsd(displayedPnlUsd, _currency)} (${isPositive ? '+' : ''}${displayedPnlPct.toStringAsFixed(2)}%)',
                  style: tokens.typography.numericSmall.copyWith(
                    color: pnlColor,
                    fontWeight: FontWeight.w700,
                    fontSize: 12,
                  ),
                ),
              ),
            ],
          ),
          if (activePoint != null) ...[
            const SizedBox(height: 4),
            Text(
              _scrubIndex != null
                  ? 'Point: ${activePoint.label} • Cost Basis: ${PortfolioAnalyticsService.formatCurrencyFromUsd(snapshot.totalCostBasisUsd, _currency, hidden: _hidden)}'
                  : 'Timeframe: ${_timeframe.label} • Cost Basis: ${PortfolioAnalyticsService.formatCurrencyFromUsd(snapshot.totalCostBasisUsd, _currency, hidden: _hidden)}',
              style: tokens.typography.caption.copyWith(
                color: tokens.textMuted,
                fontSize: 11,
              ),
            ),
          ],
          const SizedBox(height: 16),
          SizedBox(
            height: 168,
            width: double.infinity,
            child: LayoutBuilder(
              builder: (context, chartBox) {
                void updateScrub(Offset localPos) {
                  if (curve.isEmpty || chartBox.maxWidth <= 0) return;
                  final ratio =
                      (localPos.dx / chartBox.maxWidth).clamp(0.0, 1.0);
                  final idx =
                      (ratio * (curve.length - 1)).round().clamp(0, curve.length - 1);
                  if (_scrubIndex != idx) {
                    setState(() => _scrubIndex = idx);
                  }
                }

                return MouseRegion(
                  onHover: (ev) => updateScrub(ev.localPosition),
                  onExit: (_) => setState(() => _scrubIndex = null),
                  child: GestureDetector(
                    key: const ValueKey('portfolio-equity-curve-gesture'),
                    behavior: HitTestBehavior.opaque,
                    onTapDown: (d) => updateScrub(d.localPosition),
                    onHorizontalDragStart: (d) => updateScrub(d.localPosition),
                    onHorizontalDragUpdate: (d) => updateScrub(d.localPosition),
                    onHorizontalDragEnd: (_) =>
                        setState(() => _scrubIndex = null),
                    child: CustomPaint(
                      painter: _EquityCurvePainter(
                        points: curve,
                        baselineUsd: snapshot.totalCostBasisUsd,
                        lineColor: isPositive
                            ? tokens.accentPrimary
                            : tokens.statusDangerText,
                        gridColor: tokens.borderHairline,
                        scrubIndex: _scrubIndex,
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
          const SizedBox(height: 12),
          // Timeframe Selector: 1D, 7D, 30D, 90D, ALL
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: PortfolioTimeframe.values.map((tf) {
              final selected = _timeframe == tf;
              return ChoiceChip(
                key: ValueKey('portfolio-timeframe-${tf.label}'),
                label: Text(
                  tf.label,
                  style: TextStyle(
                    color: selected
                        ? tokens.onAccentPrimary
                        : tokens.textSecondary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                selected: selected,
                showCheckmark: false,
                selectedColor: tokens.accentPrimary,
                backgroundColor: tokens.bgInputWell,
                side: BorderSide(
                  color: selected ? tokens.accentPrimary : tokens.borderHairline,
                  width: tokens.borderWidthHairline,
                ),
                padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 2),
                onSelected: (_) {
                  setState(() {
                    _timeframe = tf;
                    _scrubIndex = null;
                  });
                },
              );
            }).toList(),
          ),
        ],
      ),
    );
  }

  Widget _buildCurrencySelector(EquinoxDesignTokens tokens) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: tokens.bgInputWell,
        borderRadius: EquinoxRadii.borderSm,
        border: Border.all(
          color: tokens.borderHairline,
          width: tokens.borderWidthHairline,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final item in const [
            (FiatDisplayCurrency.usd, 'USD'),
            (FiatDisplayCurrency.inr, 'INR'),
            (FiatDisplayCurrency.eqx, 'EQX'),
          ])
            InkWell(
              key: ValueKey('portfolio-currency-${item.$2}'),
              borderRadius: BorderRadius.circular(8),
              onTap: () => setState(() => _currency = item.$1),
              child: Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 9, vertical: 4.5),
                decoration: BoxDecoration(
                  color: _currency == item.$1
                      ? tokens.accentPrimary
                      : Colors.transparent,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  item.$2,
                  style: TextStyle(
                    color: _currency == item.$1
                        ? tokens.onAccentPrimary
                        : tokens.textSecondary,
                    fontSize: 10.5,
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }

  Widget _buildAllocationCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    PortfolioAnalyticsSnapshot snapshot,
  ) {
    return ArchitecturalGlassCard(
      key: const ValueKey('portfolio-allocation-card'),
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(
                'Asset Allocation (%)',
                style: tokens.typography.titleSmall.copyWith(
                  color: tokens.textPrimary,
                  fontWeight: FontWeight.w700,
                ),
              ),
              Text(
                '${snapshot.allocations.length} Assets',
                style: tokens.typography.caption.copyWith(
                  color: tokens.textMuted,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          ClipRRect(
            borderRadius: EquinoxRadii.borderPill,
            child: SizedBox(
              height: 12,
              child: snapshot.allocations.isEmpty
                  ? Container(color: tokens.bgInputWell)
                  : Row(
                      children: snapshot.allocations.map((slice) {
                        final flex = math.max(1, (slice.percentage * 10).round());
                        return Expanded(
                          flex: flex,
                          child: Container(
                            color: slice.asset.accentColor,
                          ),
                        );
                      }).toList(),
                    ),
            ),
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: snapshot.allocations.map((slice) {
              return Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell,
                  borderRadius: EquinoxRadii.borderPill,
                  border: Border.all(
                    color: tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: slice.asset.accentColor,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text(
                      '${slice.asset.symbol} ${slice.percentage.toStringAsFixed(1)}%',
                      style: tokens.typography.numericSmall.copyWith(
                        color: tokens.textPrimary,
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ],
                ),
              );
            }).toList(),
          ),
        ],
      ),
    );
  }

  Widget _buildBestWorstRow(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    PortfolioAnalyticsSnapshot snapshot,
    bool stacked,
  ) {
    final best = snapshot.bestPerformer;
    final worst = snapshot.worstPerformer;

    final bestCard = _PerformerCard(
      key: const ValueKey('portfolio-best-performer'),
      tokens: tokens,
      layout: layout,
      title: 'Best Performer',
      icon: Icons.trending_up_rounded,
      position: best,
      hidden: _hidden,
      currency: _currency,
      accent: tokens.statusSuccessText,
    );
    final worstCard = _PerformerCard(
      key: const ValueKey('portfolio-worst-performer'),
      tokens: tokens,
      layout: layout,
      title: 'Worst Performer',
      icon: Icons.trending_down_rounded,
      position: worst,
      hidden: _hidden,
      currency: _currency,
      accent: tokens.statusDangerText,
    );

    if (stacked) {
      return Column(
        children: [
          bestCard,
          SizedBox(height: layout.bentoGap),
          worstCard,
        ],
      );
    }

    return Row(
      children: [
        Expanded(child: bestCard),
        SizedBox(width: layout.bentoGap),
        Expanded(child: worstCard),
      ],
    );
  }

  Widget _buildHoldingsBucketCard(
    EquinoxDesignTokens tokens,
    EquinoxPlatformLayout layout,
    ThemePalette palette,
    List<PortfolioPosition> allPositions,
    List<PortfolioPosition> bucketPositions,
  ) {
    return ArchitecturalGlassCard(
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: [
              Text(
                'Holdings Breakdown',
                style: tokens.typography.titleSmall.copyWith(
                  color: tokens.textPrimary,
                  fontWeight: FontWeight.w700,
                ),
              ),
              Container(
                padding: const EdgeInsets.all(3),
                decoration: BoxDecoration(
                  color: tokens.bgInputWell,
                  borderRadius: EquinoxRadii.borderSm,
                  border: Border.all(
                    color: tokens.borderHairline,
                    width: tokens.borderWidthHairline,
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: PortfolioBucket.values.map((bucket) {
                    final active = _activeBucket == bucket;
                    final count =
                        allPositions.where((p) => p.bucket == bucket).length;
                    return InkWell(
                      key: ValueKey('portfolio-bucket-${bucket.label}'),
                      borderRadius: BorderRadius.circular(8),
                      onTap: () => setState(() => _activeBucket = bucket),
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 5,
                        ),
                        decoration: BoxDecoration(
                          color: active
                              ? tokens.accentPrimary
                              : Colors.transparent,
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: Text(
                          '${bucket.label} ($count)',
                          style: TextStyle(
                            color: active
                                ? tokens.onAccentPrimary
                                : tokens.textSecondary,
                            fontSize: 11,
                            fontWeight: FontWeight.w800,
                          ),
                        ),
                      ),
                    );
                  }).toList(),
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          if (bucketPositions.isEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 20),
              child: Text(
                'No ${_activeBucket.label} positions yet.',
                textAlign: TextAlign.center,
                style: tokens.typography.body.copyWith(color: tokens.textMuted),
              ),
            )
          else
            Column(
              children: List.generate(bucketPositions.length, (i) {
                final pos = bucketPositions[i];
                final isLast = i == bucketPositions.length - 1;
                final pnlPositive = pos.unrealizedPnlUsd >= 0;
                final pnlColor = pnlPositive
                    ? tokens.statusSuccessText
                    : tokens.statusDangerText;

                return Column(
                  children: [
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 10),
                      child: Row(
                        children: [
                          Container(
                            width: 36,
                            height: 36,
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              color:
                                  pos.asset.accentColor.withValues(alpha: 0.14),
                              border: Border.all(
                                color: pos.asset.accentColor
                                    .withValues(alpha: 0.4),
                              ),
                            ),
                            alignment: Alignment.center,
                            child: Text(
                              pos.asset.symbol.length > 4
                                  ? pos.asset.symbol.substring(0, 4)
                                  : pos.asset.symbol,
                              style: TextStyle(
                                color: pos.asset.accentColor,
                                fontSize: 9.5,
                                fontWeight: FontWeight.w900,
                              ),
                            ),
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  pos.asset.titleWithSymbol(),
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: tokens.typography.label.copyWith(
                                    color: tokens.textPrimary,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  pos.unlockInfo != null
                                      ? '${pos.protocolLabel ?? pos.asset.nativeNetwork} • ${pos.unlockInfo}'
                                      : '${pos.protocolLabel ?? pos.asset.nativeNetwork} • Avg Cost \$${pos.avgCostUsd < 1 ? pos.avgCostUsd.toStringAsFixed(4) : pos.avgCostUsd.toStringAsFixed(2)}',
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: tokens.typography.caption.copyWith(
                                    color: tokens.textMuted,
                                    fontSize: 10.5,
                                  ),
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          Column(
                            crossAxisAlignment: CrossAxisAlignment.end,
                            children: [
                              Text(
                                _hidden
                                    ? '••••'
                                    : PortfolioAnalyticsService
                                        .formatCurrencyFromUsd(
                                        pos.marketValueUsd,
                                        _currency,
                                      ),
                                style: tokens.typography.numericMedium.copyWith(
                                  color: tokens.textPrimary,
                                  fontSize: 13.5,
                                ),
                              ),
                              const SizedBox(height: 2),
                              Text(
                                _hidden
                                    ? '••••'
                                    : '${PortfolioAnalyticsService.formatSignedCurrencyFromUsd(pos.unrealizedPnlUsd, _currency)} (${pnlPositive ? '+' : ''}${pos.unrealizedPnlPct.toStringAsFixed(2)}%)',
                                style: tokens.typography.numericSmall.copyWith(
                                  color: pnlColor,
                                  fontSize: 10.5,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                    if (!isLast)
                      Divider(height: 1, color: tokens.borderHairline),
                  ],
                );
              }),
            ),
        ],
      ),
    );
  }
}

class _PerformerCard extends StatelessWidget {
  const _PerformerCard({
    super.key,
    required this.tokens,
    required this.layout,
    required this.title,
    required this.icon,
    required this.position,
    required this.hidden,
    required this.currency,
    required this.accent,
  });

  final EquinoxDesignTokens tokens;
  final EquinoxPlatformLayout layout;
  final String title;
  final IconData icon;
  final PortfolioPosition? position;
  final bool hidden;
  final FiatDisplayCurrency currency;
  final Color accent;

  @override
  Widget build(BuildContext context) {
    final pos = position;
    final pnlPct = pos?.unrealizedPnlPct ?? 0.0;
    final pnlColor =
        pnlPct >= 0 ? tokens.statusSuccessText : tokens.statusDangerText;

    return ArchitecturalGlassCard(
      radius: layout.cardRadius,
      padding: EdgeInsets.all(layout.cardPadding),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 15, color: accent),
              const SizedBox(width: 6),
              Text(
                title,
                style: tokens.typography.caption.copyWith(
                  color: tokens.textSecondary,
                  fontWeight: FontWeight.w700,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Text(
            pos == null ? '—' : pos.asset.titleWithSymbol(),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: tokens.typography.label.copyWith(
              color: tokens.textPrimary,
              fontSize: 13.5,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            pos == null
                ? 'No cost basis'
                : hidden
                    ? '••••'
                    : '${pnlPct >= 0 ? '+' : ''}${pnlPct.toStringAsFixed(2)}% (${PortfolioAnalyticsService.formatSignedCurrencyFromUsd(pos.unrealizedPnlUsd, currency)})',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: tokens.typography.numericSmall.copyWith(
              color: pos == null ? tokens.textMuted : pnlColor,
              fontWeight: FontWeight.w700,
              fontSize: 12,
            ),
          ),
        ],
      ),
    );
  }
}

class _EquityCurvePainter extends CustomPainter {
  const _EquityCurvePainter({
    required this.points,
    required this.baselineUsd,
    required this.lineColor,
    required this.gridColor,
    required this.scrubIndex,
  });

  final List<EquityCurvePoint> points;
  final double baselineUsd;
  final Color lineColor;
  final Color gridColor;
  final int? scrubIndex;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.length < 2) return;

    double minVal = points.first.valueUsd;
    double maxVal = points.first.valueUsd;
    for (final p in points) {
      if (p.valueUsd < minVal) minVal = p.valueUsd;
      if (p.valueUsd > maxVal) maxVal = p.valueUsd;
    }
    if (baselineUsd > 0) {
      minVal = math.min(minVal, baselineUsd);
      maxVal = math.max(maxVal, baselineUsd);
    }
    final range = (maxVal - minVal) <= 0 ? 1.0 : (maxVal - minVal);
    final padY = size.height * 0.1;
    final drawH = size.height - padY * 2;

    Offset pointToOffset(int i) {
      final x = (i / (points.length - 1)) * size.width;
      final norm = (points[i].valueUsd - minVal) / range;
      final y = padY + drawH * (1.0 - norm);
      return Offset(x, y);
    }

    // Subtle horizontal gridlines
    final gridPaint = Paint()
      ..color = gridColor
      ..strokeWidth = 1;
    for (var g = 1; g <= 3; g++) {
      final y = (size.height / 4) * g;
      canvas.drawLine(Offset(0, y), Offset(size.width, y), gridPaint);
    }

    final linePath = Path();
    final fillPath = Path();
    for (var i = 0; i < points.length; i++) {
      final pt = pointToOffset(i);
      if (i == 0) {
        linePath.moveTo(pt.dx, pt.dy);
        fillPath.moveTo(pt.dx, size.height);
        fillPath.lineTo(pt.dx, pt.dy);
      } else {
        linePath.lineTo(pt.dx, pt.dy);
        fillPath.lineTo(pt.dx, pt.dy);
      }
    }
    fillPath.lineTo(size.width, size.height);
    fillPath.close();

    final fillPaint = Paint()
      ..shader = LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        colors: [
          lineColor.withValues(alpha: 0.28),
          lineColor.withValues(alpha: 0.01),
        ],
      ).createShader(Rect.fromLTWH(0, 0, size.width, size.height));
    canvas.drawPath(fillPath, fillPaint);

    final strokePaint = Paint()
      ..color = lineColor
      ..strokeWidth = 2.2
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.drawPath(linePath, strokePaint);

    final activeIdx = (scrubIndex != null &&
            scrubIndex! >= 0 &&
            scrubIndex! < points.length)
        ? scrubIndex!
        : points.length - 1;
    final activePt = pointToOffset(activeIdx);

    if (scrubIndex != null) {
      canvas.drawLine(
        Offset(activePt.dx, 0),
        Offset(activePt.dx, size.height),
        Paint()
          ..color = lineColor.withValues(alpha: 0.45)
          ..strokeWidth = 1.2,
      );
    }
    canvas.drawCircle(
      activePt,
      6,
      Paint()..color = lineColor.withValues(alpha: 0.25),
    );
    canvas.drawCircle(
      activePt,
      3.5,
      Paint()..color = lineColor,
    );
  }

  @override
  bool shouldRepaint(covariant _EquityCurvePainter oldDelegate) =>
      oldDelegate.points != points ||
      oldDelegate.scrubIndex != scrubIndex ||
      oldDelegate.lineColor != lineColor;
}
