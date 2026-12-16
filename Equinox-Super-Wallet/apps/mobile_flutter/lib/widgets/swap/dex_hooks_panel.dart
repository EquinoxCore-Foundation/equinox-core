import 'package:flutter/material.dart';
import '../../services/equinox_dex_service.dart';
import '../../services/theme_controller.dart';

class DexHooksPanel extends StatefulWidget {
  const DexHooksPanel({
    super.key,
    required this.palette,
    required this.pools,
    required this.selectedPoolId,
    required this.activeHookId,
    required this.hooksSnapshot,
    required this.hookLogs,
    required this.nodeLive,
    required this.busy,
    required this.onSelectPool,
    required this.onSelectActiveHook,
    required this.onRefresh,
    required this.onRegisterHook,
    required this.onToggleHook,
    required this.onRemoveHook,
  });

  final ThemePalette palette;
  final List<DexPoolInfo> pools;
  final String selectedPoolId;
  final String activeHookId;
  final DexHooksSnapshot? hooksSnapshot;
  final List<DexHookLog> hookLogs;
  final bool nodeLive;
  final bool busy;
  final ValueChanged<String> onSelectPool;
  final ValueChanged<String> onSelectActiveHook;
  final VoidCallback onRefresh;
  final Future<void> Function({
    required String name,
    required String poolId,
    required String phase,
    required int priority,
    String? customHookId,
    required List<DexHookRuleSpec> rules,
  }) onRegisterHook;
  final Future<void> Function(String hookId, bool enabled) onToggleHook;
  final Future<void> Function(String hookId) onRemoveHook;

  @override
  State<DexHooksPanel> createState() => _DexHooksPanelState();
}

class _DexHooksPanelState extends State<DexHooksPanel> {
  String _phaseFilter = 'all';

  Future<void> _openCreateHookDialog() async {
    final nameCtrl = TextEditingController();
    final customIdCtrl = TextEditingController();
    final valueCtrl = TextEditingController(text: '200');
    final addressesCtrl = TextEditingController();
    var phase = 'before_swap';
    var ruleType = 'max_slippage_bps';

    final created = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      backgroundColor: widget.palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
        side: BorderSide(color: widget.palette.border),
      ),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) {
          final needsAddresses = ruleType == 'address_allowlist' ||
              ruleType == 'address_denylist';
          return Padding(
            padding: EdgeInsets.fromLTRB(
              18,
              16,
              18,
              MediaQuery.of(ctx).viewInsets.bottom + 20,
            ),
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Text(
                    'Register Programmable Swap Hook',
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 16.5,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    controller: nameCtrl,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(
                      labelText: 'Hook Name',
                      hintText: 'e.g. Slippage & Cashback Guard',
                    ),
                  ),
                  const SizedBox(height: 10),
                  TextField(
                    controller: customIdCtrl,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(
                      labelText: 'Optional Handle / Hook ID',
                      hintText: 'e.g. @builder.eqx (leave empty for auto ID)',
                    ),
                  ),
                  const SizedBox(height: 10),
                  DropdownButtonFormField<String>(
                    initialValue: phase,
                    dropdownColor: widget.palette.raisedSurface,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(labelText: 'Hook Phase'),
                    items: const [
                      DropdownMenuItem(
                        value: 'before_swap',
                        child: Text('Before Swap'),
                      ),
                      DropdownMenuItem(
                        value: 'after_swap',
                        child: Text('After Swap'),
                      ),
                      DropdownMenuItem(
                        value: 'both',
                        child: Text('Both (Before & After)'),
                      ),
                    ],
                    onChanged: (v) {
                      if (v != null) setModalState(() => phase = v);
                    },
                  ),
                  const SizedBox(height: 10),
                  DropdownButtonFormField<String>(
                    initialValue: ruleType,
                    dropdownColor: widget.palette.raisedSurface,
                    style: const TextStyle(color: Colors.white),
                    decoration:
                        const InputDecoration(labelText: 'Programmable Rule'),
                    items: const [
                      DropdownMenuItem(
                        value: 'max_slippage_bps',
                        child: Text('Max Slippage Guard (bps)'),
                      ),
                      DropdownMenuItem(
                        value: 'max_trade_size_bps',
                        child: Text('Max Trade Size / Whale Guard (bps)'),
                      ),
                      DropdownMenuItem(
                        value: 'cooldown_blocks',
                        child: Text('Per-Trader Cooldown (blocks)'),
                      ),
                      DropdownMenuItem(
                        value: 'protocol_cashback_bps',
                        child: Text('Protocol Cashback Rebate (bps)'),
                      ),
                      DropdownMenuItem(
                        value: 'fee_surcharge_bps',
                        child: Text('Dynamic Fee Delta (-90..+90 bps)'),
                      ),
                      DropdownMenuItem(
                        value: 'circuit_breaker_bps',
                        child: Text('Post-Swap Circuit Breaker (bps)'),
                      ),
                      DropdownMenuItem(
                        value: 'min_chain_height',
                        child: Text('Min Activation Block Height'),
                      ),
                      DropdownMenuItem(
                        value: 'address_allowlist',
                        child: Text('Trader Address Allowlist'),
                      ),
                      DropdownMenuItem(
                        value: 'address_denylist',
                        child: Text('Trader Address Denylist'),
                      ),
                      DropdownMenuItem(
                        value: 'emit_event',
                        child: Text('Emit Audit Event Tag'),
                      ),
                    ],
                    onChanged: (v) {
                      if (v == null) return;
                      setModalState(() {
                        ruleType = v;
                        if (v == 'emit_event') {
                          valueCtrl.text = 'vip_hook_routed';
                        } else if (v == 'cooldown_blocks') {
                          valueCtrl.text = '3';
                        } else if (v == 'protocol_cashback_bps') {
                          valueCtrl.text = '1000';
                        } else if (v == 'fee_surcharge_bps') {
                          valueCtrl.text = '10';
                        } else {
                          valueCtrl.text = '200';
                        }
                      });
                    },
                  ),
                  const SizedBox(height: 10),
                  if (needsAddresses)
                    TextField(
                      controller: addressesCtrl,
                      maxLines: 2,
                      style: const TextStyle(color: Colors.white),
                      decoration: const InputDecoration(
                        labelText: 'Addresses (comma-separated)',
                        hintText: 'teqx1..., teqx2...',
                      ),
                    )
                  else
                    TextField(
                      controller: valueCtrl,
                      style: const TextStyle(color: Colors.white),
                      decoration: InputDecoration(
                        labelText: _paramLabelFor(ruleType),
                      ),
                    ),
                  const SizedBox(height: 14),
                  ElevatedButton(
                    onPressed: () => Navigator.pop(ctx, true),
                    child: const Text('Deploy Hook to Pool'),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );

    if (created == true && mounted) {
      final name = nameCtrl.text.trim();
      if (name.isEmpty) return;
      final rule = _buildRule(
        ruleType: ruleType,
        rawValue: valueCtrl.text.trim(),
        rawAddresses: addressesCtrl.text.trim(),
      );
      if (rule == null) return;
      await widget.onRegisterHook(
        name: name,
        poolId: widget.selectedPoolId,
        phase: phase,
        priority: 10,
        customHookId: customIdCtrl.text.trim().isEmpty
            ? null
            : customIdCtrl.text.trim(),
        rules: [rule],
      );
    }

    nameCtrl.dispose();
    customIdCtrl.dispose();
    valueCtrl.dispose();
    addressesCtrl.dispose();
  }

  String _paramLabelFor(String ruleType) {
    switch (ruleType) {
      case 'max_slippage_bps':
        return 'Max Slippage (bps, 1..10000)';
      case 'max_trade_size_bps':
        return 'Max Pool Share per Swap (bps, 1..10000)';
      case 'cooldown_blocks':
        return 'Minimum Cooldown Blocks (1..100000)';
      case 'protocol_cashback_bps':
        return 'Cashback Rebate of Fee (bps, 1..5000)';
      case 'fee_surcharge_bps':
        return 'Fee Surcharge / Discount (bps, -90..90)';
      case 'circuit_breaker_bps':
        return 'Max Price Move (bps, 1..10000)';
      case 'min_chain_height':
        return 'Minimum Block Height';
      case 'emit_event':
        return 'Event Tag';
      default:
        return 'Rule Value';
    }
  }

  DexHookRuleSpec? _buildRule({
    required String ruleType,
    required String rawValue,
    required String rawAddresses,
  }) {
    switch (ruleType) {
      case 'max_slippage_bps':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'max_bps': v});
      case 'max_trade_size_bps':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'max_pool_bps': v});
      case 'cooldown_blocks':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'min_blocks': v});
      case 'protocol_cashback_bps':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'rebate_bps': v});
      case 'fee_surcharge_bps':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'delta_bps': v});
      case 'circuit_breaker_bps':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(
                type: ruleType,
                params: {'max_price_move_bps': v},
              );
      case 'min_chain_height':
        final v = int.tryParse(rawValue);
        return v == null
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'min_height': v});
      case 'emit_event':
        return rawValue.isEmpty
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'tag': rawValue});
      case 'address_allowlist':
      case 'address_denylist':
        final addrs = rawAddresses
            .split(',')
            .map((e) => e.trim())
            .where((e) => e.isNotEmpty)
            .toList();
        return addrs.isEmpty
            ? null
            : DexHookRuleSpec(type: ruleType, params: {'addresses': addrs});
      default:
        return null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final builtIns = widget.hooksSnapshot?.builtInHooks ??
        const ['standard', 'anti_whale_2pct', 'auto_dca', '@<handle>.eqx'];
    final allHooks = widget.hooksSnapshot?.hooks ?? const <DexSwapHook>[];
    final filteredHooks = _phaseFilter == 'all'
        ? allHooks
        : allHooks.where((h) => h.phase == _phaseFilter).toList();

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
                  Icon(Icons.webhook_rounded, color: palette.primary, size: 20),
                  const SizedBox(width: 8),
                  const Expanded(
                    child: Text(
                      'Programmable Swap Hooks',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 16,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Refresh hooks',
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
                'Attach pre-swap & post-swap guards, anti-whale caps, auto-DCA, cashback rebates, or @name.eqx custom routing.',
                style: TextStyle(
                  color: ThemePalette.disabledText,
                  fontSize: 11.5,
                  height: 1.35,
                ),
              ),
              const SizedBox(height: 12),
              const Text(
                'Built-In Hook Modes (tap to activate for swaps)',
                style: TextStyle(
                  color: Colors.white70,
                  fontSize: 11.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: builtIns.where((h) => !h.startsWith('@<')).map((h) {
                  final active = widget.activeHookId == h;
                  return ChoiceChip(
                    label: Text(h),
                    selected: active,
                    selectedColor: palette.primary.withValues(alpha: 0.2),
                    backgroundColor: palette.inputWell,
                    labelStyle: TextStyle(
                      color: active ? palette.primary : Colors.white70,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                    ),
                    side: BorderSide(
                      color: active ? palette.primary : palette.border,
                    ),
                    onSelected: (_) => widget.onSelectActiveHook(h),
                  );
                }).toList(),
              ),
              const SizedBox(height: 12),
              ElevatedButton.icon(
                onPressed: (!widget.nodeLive || widget.busy)
                    ? null
                    : _openCreateHookDialog,
                icon: const Icon(Icons.add_circle_outline_rounded, size: 18),
                label: Text(
                  widget.nodeLive
                      ? 'Register Custom Hook on ${widget.selectedPoolId}'
                      : 'Connect Testnet Node (9333) to Register Hook',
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
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(
                    'Registered Hooks (${filteredHooks.length})',
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 14,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  DropdownButton<String>(
                    value: _phaseFilter,
                    dropdownColor: palette.raisedSurface,
                    underline: const SizedBox.shrink(),
                    style: TextStyle(
                      color: palette.primary,
                      fontSize: 12,
                      fontWeight: FontWeight.w700,
                    ),
                    items: const [
                      DropdownMenuItem(value: 'all', child: Text('All Phases')),
                      DropdownMenuItem(
                        value: 'before_swap',
                        child: Text('before_swap'),
                      ),
                      DropdownMenuItem(
                        value: 'after_swap',
                        child: Text('after_swap'),
                      ),
                      DropdownMenuItem(value: 'both', child: Text('both')),
                    ],
                    onChanged: (v) {
                      if (v != null) setState(() => _phaseFilter = v);
                    },
                  ),
                ],
              ),
              const SizedBox(height: 10),
              if (filteredHooks.isEmpty)
                const Padding(
                  padding: EdgeInsets.symmetric(vertical: 12),
                  child: Text(
                    'No custom programmable hooks registered on this pool yet.',
                    style: TextStyle(
                      color: ThemePalette.disabledText,
                      fontSize: 12,
                    ),
                  ),
                )
              else
                for (final hook in filteredHooks) ...[
                  _hookCard(palette, hook),
                  const SizedBox(height: 10),
                ],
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
              Text(
                'Hook Execution Logs (${widget.hookLogs.length})',
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 10),
              if (widget.hookLogs.isEmpty)
                const Text(
                  'Execute a swap with hooks enabled to inspect audit logs.',
                  style: TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 12,
                  ),
                )
              else
                for (final log in widget.hookLogs.take(10)) ...[
                  _logTile(palette, log),
                  const SizedBox(height: 8),
                ],
            ],
          ),
        ),
      ],
    );
  }

  Widget _hookCard(ThemePalette palette, DexSwapHook hook) {
    final isSelected = widget.activeHookId == hook.hookId;
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(
          color: isSelected
              ? palette.primary.withValues(alpha: 0.7)
              : palette.border,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      hook.name,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 13.5,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    Text(
                      '${hook.hookId} • ${hook.phase} • p${hook.priority}',
                      style: const TextStyle(
                        color: ThemePalette.disabledText,
                        fontSize: 11,
                        fontFamily: 'monospace',
                      ),
                    ),
                  ],
                ),
              ),
              Switch(
                value: hook.enabled,
                onChanged: widget.busy
                    ? null
                    : (v) => widget.onToggleHook(hook.hookId, v),
              ),
              IconButton(
                tooltip: 'Remove hook',
                onPressed:
                    widget.busy ? null : () => widget.onRemoveHook(hook.hookId),
                icon: const Icon(
                  Icons.delete_outline_rounded,
                  color: Color(0xFFF43F5E),
                  size: 18,
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final rule in hook.rules)
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                  decoration: BoxDecoration(
                    color: palette.surface,
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(color: palette.border),
                  ),
                  child: Text(
                    rule.summary,
                    style: const TextStyle(
                      color: Colors.white70,
                      fontSize: 10.5,
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(
                'Runs: ${hook.executionCount} • Reverts: ${hook.revertCount}',
                style: const TextStyle(
                  color: ThemePalette.disabledText,
                  fontSize: 11,
                ),
              ),
              TextButton(
                onPressed: () => widget.onSelectActiveHook(hook.hookId),
                child: Text(
                  isSelected ? 'Active for Swaps' : 'Use in Swap',
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _logTile(ThemePalette palette, DexHookLog log) {
    final ok = log.allowed;
    final badgeColor = ok ? const Color(0xFF00E599) : const Color(0xFFF43F5E);
    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Expanded(
                child: Text(
                  '${log.hookId} (${log.phase})',
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                    fontFamily: 'monospace',
                  ),
                ),
              ),
              const SizedBox(width: 8),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                decoration: BoxDecoration(
                  color: badgeColor.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(999),
                ),
                child: Text(
                  ok ? 'ALLOWED' : 'REVERTED',
                  style: TextStyle(
                    color: badgeColor,
                    fontSize: 9.5,
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 4),
          Text(
            'Block #${log.blockHeight} • Fee ${log.effectiveFeeBps} bps'
            '${log.revertReason != null ? ' • ${log.revertReason}' : ''}',
            style: const TextStyle(
              color: ThemePalette.disabledText,
              fontSize: 11,
            ),
          ),
        ],
      ),
    );
  }
}
