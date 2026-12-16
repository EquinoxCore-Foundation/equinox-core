import 'package:flutter/material.dart';

import '../../services/theme_controller.dart';

/// Visual segmented bar displaying real-time proportional fee distribution
/// across LP Pool, App Builder (`@builder.eqx`), and Protocol Treasury.
class AtomicFeeSplitBar extends StatelessWidget {
  const AtomicFeeSplitBar({
    super.key,
    required this.palette,
    required this.lpAmount,
    required this.builderAmount,
    required this.protocolAmount,
    required this.tokenSymbol,
    this.builderHandle = '@builder.eqx',
    this.feeBps,
  });

  final ThemePalette palette;
  final double lpAmount;
  final double builderAmount;
  final double protocolAmount;
  final String tokenSymbol;
  final String builderHandle;
  final int? feeBps;

  static const Color lpColor = Color(0xFF10B981);
  static const Color builderColor = Color(0xFF38BDF8);
  static const Color protocolColor = Color(0xFFF59E0B);

  @override
  Widget build(BuildContext context) {
    final safeLp = lpAmount.isFinite && lpAmount > 0 ? lpAmount : 0.0;
    final safeBuilder =
        builderAmount.isFinite && builderAmount > 0 ? builderAmount : 0.0;
    final safeProtocol =
        protocolAmount.isFinite && protocolAmount > 0 ? protocolAmount : 0.0;
    final total = safeLp + safeBuilder + safeProtocol;

    final double lpRatio = total > 0 ? safeLp / total : 0.50;
    final double builderRatio = total > 0 ? safeBuilder / total : 0.3333;
    final double protocolRatio = total > 0 ? safeProtocol / total : 0.1667;

    final int lpFlex = (lpRatio * 10000).round().clamp(1, 10000);
    final int builderFlex = (builderRatio * 10000).round().clamp(1, 10000);
    final int protocolFlex = (protocolRatio * 10000).round().clamp(1, 10000);

    final handleLabel =
        builderHandle.trim().isEmpty ? '@builder.eqx' : builderHandle.trim();

    return Container(
      key: const ValueKey('atomic-fee-split-bar'),
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: palette.surface.withValues(alpha: 0.72),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 4,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.pie_chart_rounded,
                    size: 13.5,
                    color: palette.primary,
                  ),
                  const SizedBox(width: 6),
                  const Text(
                    'Atomic Fee Split Bar',
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ],
              ),
              Text(
                feeBps != null
                    ? '$feeBps bps • ${total.toStringAsFixed(6)} $tokenSymbol'
                    : '${total.toStringAsFixed(6)} $tokenSymbol',
                style: TextStyle(
                  color: palette.primary,
                  fontSize: 10.5,
                  fontWeight: FontWeight.w700,
                  fontFamily: 'monospace',
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          ClipRRect(
            borderRadius: BorderRadius.circular(999),
            child: SizedBox(
              height: 10,
              child: Row(
                children: [
                  Expanded(
                    flex: lpFlex,
                    child: AnimatedContainer(
                      key: const ValueKey('atomic-split-lp-segment'),
                      duration: const Duration(milliseconds: 240),
                      color: lpColor,
                    ),
                  ),
                  const SizedBox(width: 2),
                  Expanded(
                    flex: builderFlex,
                    child: AnimatedContainer(
                      key: const ValueKey('atomic-split-builder-segment'),
                      duration: const Duration(milliseconds: 240),
                      color: builderColor,
                    ),
                  ),
                  const SizedBox(width: 2),
                  Expanded(
                    flex: protocolFlex,
                    child: AnimatedContainer(
                      key: const ValueKey('atomic-split-protocol-segment'),
                      duration: const Duration(milliseconds: 240),
                      color: protocolColor,
                    ),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 10,
            runSpacing: 6,
            children: [
              _LegendChip(
                color: lpColor,
                label: 'LP Pool ${(lpRatio * 100).toStringAsFixed(1)}%',
              ),
              _LegendChip(
                color: builderColor,
                label:
                    'Builder ($handleLabel) ${(builderRatio * 100).toStringAsFixed(1)}%',
              ),
              _LegendChip(
                color: protocolColor,
                label:
                    'Protocol Treasury ${(protocolRatio * 100).toStringAsFixed(1)}%',
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _LegendChip extends StatelessWidget {
  const _LegendChip({required this.color, required this.label});

  final Color color;
  final String label;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 7,
          height: 7,
          decoration: BoxDecoration(
            color: color,
            shape: BoxShape.circle,
          ),
        ),
        const SizedBox(width: 5),
        Text(
          label,
          style: const TextStyle(
            color: Colors.white70,
            fontSize: 10.5,
            fontWeight: FontWeight.w600,
          ),
        ),
      ],
    );
  }
}
