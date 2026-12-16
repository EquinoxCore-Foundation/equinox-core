import 'package:flutter/material.dart';
import '../../services/equinox_dex_service.dart';
import '../../services/theme_controller.dart';

class DexLiquidityPanel extends StatefulWidget {
  const DexLiquidityPanel({
    super.key,
    required this.palette,
    required this.pools,
    required this.selectedPoolId,
    required this.providerAddress,
    required this.nodeLive,
    required this.busy,
    required this.onSelectPool,
    required this.onRefresh,
    required this.onCreatePool,
    required this.onAddLiquidity,
    required this.onRemoveLiquidity,
  });

  final ThemePalette palette;
  final List<DexPoolInfo> pools;
  final String selectedPoolId;
  final String providerAddress;
  final bool nodeLive;
  final bool busy;
  final ValueChanged<String> onSelectPool;
  final VoidCallback onRefresh;
  final Future<void> Function({
    required String tokenA,
    required String tokenB,
    required String tier,
    required bool dynamicEnabled,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
  }) onCreatePool;
  final Future<void> Function({
    required String poolId,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
    int? lockUntilHeight,
  }) onAddLiquidity;
  final Future<void> Function({
    required String poolId,
    required BigInt lpSharesAtomic,
  }) onRemoveLiquidity;

  @override
  State<DexLiquidityPanel> createState() => _DexLiquidityPanelState();
}

class _DexLiquidityPanelState extends State<DexLiquidityPanel> {
  final TextEditingController _amountACtrl = TextEditingController(text: '100');
  final TextEditingController _amountBCtrl = TextEditingController(text: '50');
  final TextEditingController _lockHeightCtrl = TextEditingController();
  double _withdrawPct = 25;

  @override
  void dispose() {
    _amountACtrl.dispose();
    _amountBCtrl.dispose();
    _lockHeightCtrl.dispose();
    super.dispose();
  }

  DexPoolInfo? _selectedPool() {
    for (final p in widget.pools) {
      if (p.poolId == widget.selectedPoolId) return p;
    }
    return widget.pools.isNotEmpty ? widget.pools.first : null;
  }

  void _autoFillTokenB(DexPoolInfo pool) {
    final a = double.tryParse(_amountACtrl.text.trim()) ?? 0;
    if (a <= 0 || pool.reserveADouble <= 0 || pool.reserveBDouble <= 0) {
      return;
    }
    final b = a * (pool.reserveBDouble / pool.reserveADouble);
    _amountBCtrl.text = b.toStringAsFixed(4);
  }

  Future<void> _openCreatePoolDialog() async {
    final tokenACtrl = TextEditingController(text: 'EQX');
    final tokenBCtrl = TextEditingController(text: 'USDC');
    final initACtrl = TextEditingController(text: '1000');
    final initBCtrl = TextEditingController(text: '1000');
    var tier = 'stable';
    var dynamicEnabled = true;

    final confirmed = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      backgroundColor: widget.palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
        side: BorderSide(color: widget.palette.border),
      ),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) => Padding(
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
                  'Create Liquidity Pool',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 16.5,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: tokenACtrl,
                        style: const TextStyle(color: Colors.white),
                        decoration: const InputDecoration(labelText: 'Token A'),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: TextField(
                        controller: tokenBCtrl,
                        style: const TextStyle(color: Colors.white),
                        decoration: const InputDecoration(labelText: 'Token B'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: initACtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                          decimal: true,
                        ),
                        style: const TextStyle(color: Colors.white),
                        decoration:
                            const InputDecoration(labelText: 'Initial Token A'),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: TextField(
                        controller: initBCtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                          decimal: true,
                        ),
                        style: const TextStyle(color: Colors.white),
                        decoration:
                            const InputDecoration(labelText: 'Initial Token B'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                DropdownButtonFormField<String>(
                  initialValue: tier,
                  dropdownColor: widget.palette.raisedSurface,
                  style: const TextStyle(color: Colors.white),
                  decoration: const InputDecoration(labelText: 'Fee Tier'),
                  items: const [
                    DropdownMenuItem(
                      value: 'stable',
                      child: Text('Stable (3 bps / 0.03%)'),
                    ),
                    DropdownMenuItem(
                      value: 'standard',
                      child: Text('Standard (30 bps / 0.30%)'),
                    ),
                    DropdownMenuItem(
                      value: 'high_volatility',
                      child: Text('High Volatility (90 bps / 0.90%)'),
                    ),
                  ],
                  onChanged: (v) {
                    if (v != null) setModalState(() => tier = v);
                  },
                ),
                const SizedBox(height: 6),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text(
                    'Dynamic Fee Auto-Scaling',
                    style: TextStyle(color: Colors.white, fontSize: 13),
                  ),
                  value: dynamicEnabled,
                  onChanged: (v) => setModalState(() => dynamicEnabled = v),
                ),
                const SizedBox(height: 12),
                ElevatedButton(
                  onPressed: () => Navigator.pop(ctx, true),
                  child: const Text('Create & Seed Pool'),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    if (confirmed == true && mounted) {
      try {
        final aAtomic = EquinoxDexService.decimalToAtomic(initACtrl.text);
        final bAtomic = EquinoxDexService.decimalToAtomic(initBCtrl.text);
        await widget.onCreatePool(
          tokenA: tokenACtrl.text.trim().toUpperCase(),
          tokenB: tokenBCtrl.text.trim().toUpperCase(),
          tier: tier,
          dynamicEnabled: dynamicEnabled,
          amountAAtomic: aAtomic,
          amountBAtomic: bAtomic,
        );
      } catch (_) {}
    }

    tokenACtrl.dispose();
    tokenBCtrl.dispose();
    initACtrl.dispose();
    initBCtrl.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final pool = _selectedPool();
    final userShares = pool?.providerLpSharesAtomic ?? BigInt.zero;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.all(16),
          decoration: eqxElevatedCardDecoration(palette, radius: 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.water_drop_rounded, color: palette.primary, size: 20),
                  const SizedBox(width: 8),
                  const Expanded(
                    child: Text(
                      'Liquidity Management',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 16,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ),
                  TextButton.icon(
                    onPressed: (!widget.nodeLive || widget.busy)
                        ? null
                        : _openCreatePoolDialog,
                    icon: const Icon(Icons.add_rounded, size: 17),
                    label: const Text('New Pool'),
                  ),
                  IconButton(
                    tooltip: 'Refresh pools',
                    onPressed: widget.busy ? null : widget.onRefresh,
                    icon: Icon(
                      Icons.refresh_rounded,
                      color: palette.primary,
                      size: 19,
                    ),
                  ),
                ],
              ),
              if (widget.pools.isNotEmpty) ...[
                const SizedBox(height: 10),
                DropdownButtonFormField<String>(
                  key: ValueKey('lp-pool-${pool?.poolId}'),
                  initialValue: pool?.poolId,
                  dropdownColor: palette.raisedSurface,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 13.5,
                    fontWeight: FontWeight.w700,
                  ),
                  decoration: InputDecoration(
                    labelText: 'Active Liquidity Pool',
                    labelStyle: const TextStyle(
                      color: ThemePalette.disabledText,
                    ),
                    filled: true,
                    fillColor: palette.inputWell,
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(12),
                      borderSide: BorderSide(color: palette.border),
                    ),
                  ),
                  items: widget.pools
                      .map(
                        (p) => DropdownMenuItem<String>(
                          value: p.poolId,
                          child: Text(
                            '${p.poolId} • ${p.feeTier.effectiveFeeBps} bps',
                          ),
                        ),
                      )
                      .toList(),
                  onChanged: (v) {
                    if (v != null) widget.onSelectPool(v);
                  },
                ),
              ],
              if (pool != null) ...[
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
                        '${pool.tokenA} Reserve',
                        '${EquinoxDexService.formatAtomic(pool.reserveAAtomic)} ${pool.tokenA}',
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        '${pool.tokenB} Reserve',
                        '${EquinoxDexService.formatAtomic(pool.reserveBAtomic)} ${pool.tokenB}',
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'Spot Price',
                        '1 ${pool.tokenA} ≈ ${pool.spotPrice.toStringAsFixed(6)} ${pool.tokenB}',
                        valueColor: palette.primary,
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'LP Accrued Fees',
                        '${EquinoxDexService.formatAtomic(pool.lpFeesAAtomic)} ${pool.tokenA} / ${EquinoxDexService.formatAtomic(pool.lpFeesBAtomic)} ${pool.tokenB}',
                      ),
                      const SizedBox(height: 6),
                      _statRow(
                        'Your LP Shares',
                        '${userShares.toString()} (${pool.providerSharePct.toStringAsFixed(2)}%)',
                        valueColor: const Color(0xFF38BDF8),
                      ),
                      if (pool.providerLockUntilHeight > 0) ...[
                        const SizedBox(height: 6),
                        _statRow(
                          'LP Lock Status',
                          pool.providerLpLocked
                              ? 'Locked until block #${pool.providerLockUntilHeight}'
                              : 'Unlocked (was #${pool.providerLockUntilHeight})',
                          valueColor: pool.providerLpLocked
                              ? const Color(0xFFF59E0B)
                              : const Color(0xFF00E599),
                        ),
                      ],
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
        if (pool != null) ...[
          const SizedBox(height: 14),
          Container(
            padding: const EdgeInsets.all(16),
            decoration: eqxElevatedCardDecoration(palette, radius: 20),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  'Add Liquidity (${pool.tokenA} + ${pool.tokenB})',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 14.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _amountACtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                          decimal: true,
                        ),
                        onChanged: (_) => _autoFillTokenB(pool),
                        style: const TextStyle(color: Colors.white),
                        decoration: InputDecoration(
                          labelText: '${pool.tokenA} Amount',
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: TextField(
                        controller: _amountBCtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                          decimal: true,
                        ),
                        style: const TextStyle(color: Colors.white),
                        decoration: InputDecoration(
                          labelText: '${pool.tokenB} Amount',
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _lockHeightCtrl,
                  keyboardType: TextInputType.number,
                  style: const TextStyle(color: Colors.white),
                  decoration: const InputDecoration(
                    labelText: 'Optional LP Lock Until Block Height',
                    hintText: 'Leave blank for unlocked LP shares',
                  ),
                ),
                const SizedBox(height: 12),
                ElevatedButton(
                  onPressed: (!widget.nodeLive ||
                          widget.busy ||
                          widget.providerAddress.trim().isEmpty)
                      ? null
                      : () async {
                          final aAtomic = EquinoxDexService.decimalToAtomic(
                            _amountACtrl.text,
                          );
                          final bAtomic = EquinoxDexService.decimalToAtomic(
                            _amountBCtrl.text,
                          );
                          final lockH =
                              int.tryParse(_lockHeightCtrl.text.trim());
                          await widget.onAddLiquidity(
                            poolId: pool.poolId,
                            amountAAtomic: aAtomic,
                            amountBAtomic: bAtomic,
                            lockUntilHeight: lockH,
                          );
                        },
                  child: Text(
                    widget.providerAddress.trim().isEmpty
                        ? 'Unlock Wallet to Add Liquidity'
                        : 'Supply Liquidity',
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
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    const Text(
                      'Remove Liquidity',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    Text(
                      '${_withdrawPct.round()}%',
                      style: TextStyle(
                        color: palette.primary,
                        fontSize: 13,
                        fontWeight: FontWeight.w800,
                        fontFamily: 'monospace',
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  children: [25.0, 50.0, 75.0, 100.0].map((pct) {
                    final selected = _withdrawPct == pct;
                    return ChoiceChip(
                      label: Text('${pct.round()}%'),
                      selected: selected,
                      selectedColor: palette.primary.withValues(alpha: 0.2),
                      backgroundColor: palette.inputWell,
                      labelStyle: TextStyle(
                        color: selected ? palette.primary : Colors.white70,
                        fontWeight: FontWeight.w700,
                      ),
                      side: BorderSide(
                        color: selected ? palette.primary : palette.border,
                      ),
                      onSelected: (_) => setState(() => _withdrawPct = pct),
                    );
                  }).toList(),
                ),
                const SizedBox(height: 10),
                Builder(
                  builder: (_) {
                    final sharesToBurn = (userShares *
                            BigInt.from(_withdrawPct.round())) ~/
                        BigInt.from(100);
                    return ElevatedButton(
                      onPressed: (!widget.nodeLive ||
                              widget.busy ||
                              sharesToBurn <= BigInt.zero ||
                              pool.providerLpLocked)
                          ? null
                          : () => widget.onRemoveLiquidity(
                                poolId: pool.poolId,
                                lpSharesAtomic: sharesToBurn,
                              ),
                      child: Text(
                        pool.providerLpLocked
                            ? 'LP Locked Until #${pool.providerLockUntilHeight}'
                            : sharesToBurn <= BigInt.zero
                                ? 'No LP Shares to Withdraw'
                                : 'Withdraw ${_withdrawPct.round()}% LP ($sharesToBurn shares)',
                      ),
                    );
                  },
                ),
              ],
            ),
          ),
        ],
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
              fontSize: 11.5,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
            ),
          ),
        ),
      ],
    );
  }
}
