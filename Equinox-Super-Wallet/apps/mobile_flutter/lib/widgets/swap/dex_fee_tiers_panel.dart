import 'package:flutter/material.dart';
import '../../services/equinox_dex_service.dart';
import '../../services/theme_controller.dart';

class DexFeeTiersPanel extends StatefulWidget {
  const DexFeeTiersPanel({
    super.key,
    required this.palette,
    required this.pools,
    required this.selectedPoolId,
    required this.feeSnapshot,
    required this.nodeLive,
    required this.busy,
    required this.onSelectPool,
    required this.onRefresh,
    required this.onApplyFeeTier,
  });

  final ThemePalette palette;
  final List<DexPoolInfo> pools;
  final String selectedPoolId;
  final DexFeeTiersSnapshot? feeSnapshot;
  final bool nodeLive;
  final bool busy;
  final ValueChanged<String> onSelectPool;
  final VoidCallback onRefresh;
  final Future<void> Function({
    required String poolId,
    required String tier,
    required bool dynamicEnabled,
  }) onApplyFeeTier;

  @override
  State<DexFeeTiersPanel> createState() => _DexFeeTiersPanelState();
}

class _DexFeeTiersPanelState extends State<DexFeeTiersPanel> {
  String _selectedTier = 'standard';
  bool _dynamicEnabled = true;
  String? _syncedPoolId;

  @override
  void didUpdateWidget(covariant DexFeeTiersPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_syncedPoolId != widget.selectedPoolId ||
        oldWidget.feeSnapshot != widget.feeSnapshot) {
      _syncFromPool();
    }
  }

  @override
  void initState() {
    super.initState();
    _syncFromPool();
  }

  void _syncFromPool() {
    final tierCfg = widget.feeSnapshot?.poolFeeTiers[widget.selectedPoolId] ??
        _findSelectedPool()?.feeTier;
    if (tierCfg != null) {
      _selectedTier = tierCfg.tierName;
      _dynamicEnabled = tierCfg.dynamicEnabled;
      _syncedPoolId = widget.selectedPoolId;
    }
  }

  DexPoolInfo? _findSelectedPool() {
    for (final p in widget.pools) {
      if (p.poolId == widget.selectedPoolId) return p;
    }
    return widget.pools.isNotEmpty ? widget.pools.first : null;
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final pool = _findSelectedPool();
    final activeTier =
        widget.feeSnapshot?.poolFeeTiers[widget.selectedPoolId] ?? pool?.feeTier;
    final split = widget.feeSnapshot?.proportionalSplit ??
        const DexFeeSplitConfig(
          lpReserveBps: 5000,
          builderBps: 3333,
          founderTreasuryBps: 1667,
          bpsDenominator: 10000,
        );
    final presets = widget.feeSnapshot?.supportedTiers.isNotEmpty == true
        ? widget.feeSnapshot!.supportedTiers
        : const [
            DexFeeTierPresetInfo(
              name: 'stable',
              feeBps: 3,
              description: '0.03% — Stable Pairs',
            ),
            DexFeeTierPresetInfo(
              name: 'standard',
              feeBps: 30,
              description: '0.30% — Standard Pairs (Default)',
            ),
            DexFeeTierPresetInfo(
              name: 'high_volatility',
              feeBps: 90,
              description: '0.90% — High Volatility / New Launches',
            ),
          ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.all(16),
          decoration: eqxElevatedCardDecoration(palette, radius: 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(Icons.tune_rounded, color: palette.primary, size: 20),
                  const SizedBox(width: 8),
                  const Expanded(
                    child: Text(
                      'Dynamic Fee Tiers',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 16,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Refresh fee tiers',
                    onPressed: widget.busy ? null : widget.onRefresh,
                    icon: Icon(
                      Icons.refresh_rounded,
                      color: palette.primary,
                      size: 19,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 6),
              const Text(
                'Auto-scales pool swap fees (3 / 30 / 90 bps) from trade impact, volatility EMA, and mempool congestion.',
                style: TextStyle(
                  color: ThemePalette.disabledText,
                  fontSize: 11.5,
                  height: 1.35,
                ),
              ),
              if (widget.pools.isNotEmpty) ...[
                const SizedBox(height: 12),
                _buildPoolSelector(palette),
              ],
              if (activeTier != null) ...[
                const SizedBox(height: 14),
                Container(
                  padding: const EdgeInsets.all(12),
                  decoration: BoxDecoration(
                    color: palette.inputWell,
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(color: palette.border),
                  ),
                  child: Column(
                    children: [
                      _statRow(
                        'Active Tier',
                        '${activeTier.tierName.toUpperCase()} (${activeTier.baseFeeBps} bps)',
                        valueColor: Colors.white,
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'Effective Fee',
                        '${activeTier.effectiveFeeBps} bps (${(activeTier.effectiveFeeBps / 100).toStringAsFixed(2)}%)',
                        valueColor: palette.primary,
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'Volatility EMA / Mempool',
                        '${activeTier.volatilityEmaBps} bps • ${widget.feeSnapshot?.mempoolPendingTxns ?? 0} pending tx',
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'Anti-Whale Drain Cap',
                        '${((widget.feeSnapshot?.antiWhaleMaxDrainBps ?? 500) / 100).toStringAsFixed(1)}% max reserve drain',
                      ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: 14),
        Container(
          padding: const EdgeInsets.all(16),
          decoration: eqxElevatedCardDecoration(palette, radius: 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const Text(
                'Configure Pool Fee Tier',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 14.5,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 12),
              for (final preset in presets) ...[
                _tierCard(palette, preset),
                const SizedBox(height: 8),
              ],
              const SizedBox(height: 6),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                decoration: BoxDecoration(
                  color: palette.inputWell,
                  borderRadius: BorderRadius.circular(14),
                  border: Border.all(color: palette.border),
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const Text(
                            'Dynamic Auto-Scaling',
                            style: TextStyle(
                              color: Colors.white,
                              fontSize: 13,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            _dynamicEnabled
                                ? 'Escalate 3 → 30 → 90 bps during high impact or volatility'
                                : 'Static fixed base fee tier regardless of volatility',
                            style: const TextStyle(
                              color: ThemePalette.disabledText,
                              fontSize: 11,
                            ),
                          ),
                        ],
                      ),
                    ),
                    Switch(
                      value: _dynamicEnabled,
                      onChanged: (v) => setState(() => _dynamicEnabled = v),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 14),
              ElevatedButton(
                onPressed: (!widget.nodeLive || widget.busy)
                    ? null
                    : () => widget.onApplyFeeTier(
                          poolId: widget.selectedPoolId,
                          tier: _selectedTier,
                          dynamicEnabled: _dynamicEnabled,
                        ),
                child: Text(
                  widget.busy
                      ? 'Updating Fee Tier...'
                      : widget.nodeLive
                          ? 'Apply Fee Tier to ${widget.selectedPoolId}'
                          : 'Connect Testnet Node (9333) to Apply',
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 14),
        Container(
          padding: const EdgeInsets.all(16),
          decoration: eqxElevatedCardDecoration(palette, radius: 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text(
                '3-Way Proportional Fee Split',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 10),
              _splitBar(
                palette,
                'LP Reserve',
                split.lpReserveBps,
                palette.primary,
              ),
              const SizedBox(height: 8),
              _splitBar(
                palette,
                'Builder / Hook Owner',
                split.builderBps,
                const Color(0xFF38BDF8),
              ),
              const SizedBox(height: 8),
              _splitBar(
                palette,
                'Founder Treasury',
                split.founderTreasuryBps,
                const Color(0xFFF5B731),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildPoolSelector(ThemePalette palette) {
    final currentPoolId =
        widget.pools.any((p) => p.poolId == widget.selectedPoolId)
            ? widget.selectedPoolId
            : widget.pools.first.poolId;
    return DropdownButtonFormField<String>(
      key: ValueKey('fee-tier-pool-$currentPoolId'),
      initialValue: currentPoolId,
      dropdownColor: palette.raisedSurface,
      decoration: InputDecoration(
        labelText: 'Target DEX Pool',
        labelStyle: const TextStyle(color: ThemePalette.disabledText),
        filled: true,
        fillColor: palette.inputWell,
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(12),
          borderSide: BorderSide(color: palette.border),
        ),
      ),
      style: const TextStyle(
        color: Colors.white,
        fontSize: 13.5,
        fontWeight: FontWeight.w700,
      ),
      items: widget.pools
          .map(
            (p) => DropdownMenuItem<String>(
              value: p.poolId,
              child: Text('${p.poolId} (${p.tokenA}/${p.tokenB})'),
            ),
          )
          .toList(),
      onChanged: (val) {
        if (val != null) {
          widget.onSelectPool(val);
        }
      },
    );
  }

  Widget _tierCard(ThemePalette palette, DexFeeTierPresetInfo preset) {
    final selected = _selectedTier == preset.name;
    return InkWell(
      borderRadius: BorderRadius.circular(14),
      onTap: () => setState(() => _selectedTier = preset.name),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
        decoration: BoxDecoration(
          color: selected
              ? palette.primary.withValues(alpha: 0.12)
              : palette.inputWell,
          borderRadius: BorderRadius.circular(14),
          border: Border.all(
            color: selected
                ? palette.primary.withValues(alpha: 0.65)
                : palette.border,
          ),
        ),
        child: Row(
          children: [
            Icon(
              selected
                  ? Icons.radio_button_checked_rounded
                  : Icons.radio_button_unchecked_rounded,
              color: selected ? palette.primary : ThemePalette.disabledText,
              size: 18,
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    preset.name.replaceAll('_', ' ').toUpperCase(),
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  Text(
                    preset.description,
                    style: const TextStyle(
                      color: ThemePalette.disabledText,
                      fontSize: 11,
                    ),
                  ),
                ],
              ),
            ),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
              decoration: BoxDecoration(
                color: palette.surface,
                borderRadius: BorderRadius.circular(999),
                border: Border.all(color: palette.border),
              ),
              child: Text(
                '${preset.feeBps} bps',
                style: TextStyle(
                  color: selected ? palette.primary : Colors.white70,
                  fontSize: 11,
                  fontWeight: FontWeight.w800,
                  fontFamily: 'monospace',
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _splitBar(
    ThemePalette palette,
    String label,
    int bps,
    Color color,
  ) {
    final pct = bps / 100.0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Text(
              label,
              style: const TextStyle(color: Colors.white70, fontSize: 12),
            ),
            Text(
              '${pct.toStringAsFixed(2)}% ($bps bps)',
              style: TextStyle(
                color: color,
                fontSize: 12,
                fontWeight: FontWeight.w700,
                fontFamily: 'monospace',
              ),
            ),
          ],
        ),
        const SizedBox(height: 5),
        ClipRRect(
          borderRadius: BorderRadius.circular(999),
          child: LinearProgressIndicator(
            value: (bps / 10000).clamp(0.0, 1.0),
            minHeight: 6,
            backgroundColor: palette.inputWell,
            color: color,
          ),
        ),
      ],
    );
  }

  Widget _statRow(String label, String value, {Color? valueColor}) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        Flexible(
          child: Text(
            label,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: ThemePalette.disabledText,
              fontSize: 11.5,
            ),
          ),
        ),
        const SizedBox(width: 8),
        Flexible(
          child: Text(
            value,
            textAlign: TextAlign.right,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: valueColor ?? Colors.white,
              fontSize: 12,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
            ),
          ),
        ),
      ],
    );
  }
}
