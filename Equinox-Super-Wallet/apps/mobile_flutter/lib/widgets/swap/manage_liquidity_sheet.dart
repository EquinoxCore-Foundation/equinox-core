import 'package:flutter/material.dart';
import '../../services/equinox_dex_service.dart';
import '../../services/network_controller.dart';
import '../../services/theme_controller.dart';

class ManageLiquiditySheet extends StatefulWidget {
  const ManageLiquiditySheet({
    super.key,
    required this.palette,
    required this.dex,
    required this.initialPoolId,
    required this.initialFeeTierBps,
    required this.providerAddress,
    required this.pools,
    required this.onPoolStateChanged,
  });

  final ThemePalette palette;
  final EquinoxDexService dex;
  final String initialPoolId;
  final int initialFeeTierBps;
  final String providerAddress;
  final List<DexPoolInfo> pools;
  final Future<void> Function() onPoolStateChanged;

  @override
  State<ManageLiquiditySheet> createState() => _ManageLiquiditySheetState();
}

class _ManageLiquiditySheetState extends State<ManageLiquiditySheet> {
  final TextEditingController _eqxCtrl = TextEditingController(text: '100');
  final TextEditingController _usdtCtrl = TextEditingController(text: '50');

  late String _selectedPoolId;
  late int _selectedFeeTierBps;
  double _withdrawPct = 25;
  bool _busy = false;
  String? _statusMsg;
  bool _statusIsError = false;
  String? _walletBalanceEqx;
  DexPoolInfo? _livePool;

  @override
  void initState() {
    super.initState();
    _selectedPoolId = widget.initialPoolId;
    _selectedFeeTierBps = widget.initialFeeTierBps;
    for (final p in widget.pools) {
      if (p.poolId == _selectedPoolId) {
        _livePool = p;
        break;
      }
    }
    if (_livePool == null && widget.pools.isNotEmpty) {
      _livePool = widget.pools.first;
      _selectedPoolId = _livePool!.poolId;
    }
    _refreshLocalBalances();
  }

  @override
  void dispose() {
    _eqxCtrl.dispose();
    _usdtCtrl.dispose();
    super.dispose();
  }

  String _tierNameForBps(int bps) {
    if (bps == 3) return 'stable';
    if (bps == 90) return 'high_volatility';
    return 'standard';
  }

  String _tokenLabel(String sym) {
    final isTestnet = NetworkController.instance.config.isTestnet;
    if (!isTestnet) return sym;
    if (sym == 'EQX') return 'tEQX';
    if (sym == 'USDT') return 'tUSDT';
    return sym;
  }

  Future<void> _refreshLocalBalances() async {
    final provider = widget.providerAddress.trim();
    try {
      final pool = await widget.dex.getPoolInfo(
        poolId: _selectedPoolId,
        provider: provider.isEmpty ? null : provider,
      );
      if (mounted) {
        setState(() {
          _livePool = pool;
          _selectedFeeTierBps = pool.feeTier.baseFeeBps;
        });
      }
    } catch (_) {}

    if (provider.isNotEmpty) {
      try {
        final bal = await widget.dex.rpc.getBalance(provider);
        final formatted = bal['balance_eqx']?.toString();
        if (mounted && formatted != null) {
          setState(() => _walletBalanceEqx = formatted);
        }
      } catch (_) {}
    }
  }

  void _autoFillTokenB(DexPoolInfo pool) {
    final a = double.tryParse(_eqxCtrl.text.trim()) ?? 0;
    if (a <= 0 || pool.reserveADouble <= 0 || pool.reserveBDouble <= 0) return;
    final b = a * (pool.reserveBDouble / pool.reserveADouble);
    _usdtCtrl.text = b.toStringAsFixed(4);
  }

  Future<void> _handleAddLiquidity() async {
    final provider = widget.providerAddress.trim();
    if (provider.isEmpty) {
      setState(() {
        _statusIsError = true;
        _statusMsg = 'Unlock your wallet vault first to add liquidity.';
      });
      return;
    }

    setState(() {
      _busy = true;
      _statusMsg = null;
    });

    try {
      final amountA = EquinoxDexService.decimalToAtomic(_eqxCtrl.text);
      final amountB = EquinoxDexService.decimalToAtomic(_usdtCtrl.text);

      final currentBps = _livePool?.feeTier.baseFeeBps;
      if (currentBps != null && currentBps != _selectedFeeTierBps) {
        await widget.dex.setPoolFeeTier(
          poolId: _selectedPoolId,
          tier: _tierNameForBps(_selectedFeeTierBps),
          dynamicEnabled: true,
        );
      }

      final res = await widget.dex.addLiquidity(
        poolId: _selectedPoolId,
        provider: provider,
        amountAAtomic: amountA,
        amountBAtomic: amountB,
      );

      NetworkController.instance.notifyBalanceUpdated();
      await _refreshLocalBalances();
      await widget.onPoolStateChanged();

      if (mounted) {
        setState(() {
          _statusIsError = false;
          _statusMsg =
              'Added liquidity to ${res.poolId} (+${res.mintedLpShares} LP shares)';
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _statusIsError = true;
          _statusMsg = 'Add liquidity failed: $e';
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _handleRemoveLiquidity() async {
    final provider = widget.providerAddress.trim();
    final shares = _livePool?.providerLpSharesAtomic ?? BigInt.zero;
    final burnShares =
        (shares * BigInt.from(_withdrawPct.round())) ~/ BigInt.from(100);
    if (provider.isEmpty || burnShares <= BigInt.zero) {
      setState(() {
        _statusIsError = true;
        _statusMsg = 'No LP shares available to withdraw.';
      });
      return;
    }

    setState(() {
      _busy = true;
      _statusMsg = null;
    });

    try {
      final res = await widget.dex.removeLiquidity(
        poolId: _selectedPoolId,
        provider: provider,
        lpSharesAtomic: burnShares,
      );

      NetworkController.instance.notifyBalanceUpdated();
      await _refreshLocalBalances();
      await widget.onPoolStateChanged();

      if (mounted) {
        setState(() {
          _statusIsError = false;
          _statusMsg =
              'Withdrew ${EquinoxDexService.formatAtomic(res.withdrawnAAtomic)} ${_tokenLabel(_livePool?.tokenA ?? 'EQX')} + '
              '${EquinoxDexService.formatAtomic(res.withdrawnBAtomic)} ${_tokenLabel(_livePool?.tokenB ?? 'USDT')}';
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _statusIsError = true;
          _statusMsg = 'Remove liquidity failed: $e';
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final pool = _livePool;
    final tokenALabel = _tokenLabel(pool?.tokenA ?? 'EQX');
    final tokenBLabel = _tokenLabel(pool?.tokenB ?? 'USDT');
    final userShares = pool?.providerLpSharesAtomic ?? BigInt.zero;
    final burnShares =
        (userShares * BigInt.from(_withdrawPct.round())) ~/ BigInt.from(100);

    const tiers = <(int, String)>[
      (3, '0.03% Stable'),
      (30, '0.30% Standard'),
      (90, '0.90% Volatile'),
    ];

    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [palette.cardGradientTop, palette.cardGradientBottom],
        ),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
      ),
      padding: EdgeInsets.fromLTRB(
        18,
        14,
        18,
        MediaQuery.of(context).viewInsets.bottom + 24,
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Center(
              child: Container(
                width: 42,
                height: 4,
                decoration: BoxDecoration(
                  color: palette.border,
                  borderRadius: BorderRadius.circular(10),
                ),
              ),
            ),
            const SizedBox(height: 14),
            Row(
              children: [
                Icon(Icons.water_drop_rounded, color: palette.primary, size: 22),
                const SizedBox(width: 8),
                const Expanded(
                  child: Text(
                    'Pool Liquidity',
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 17,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
                IconButton(
                  tooltip: 'Refresh balances',
                  onPressed: _busy ? null : _refreshLocalBalances,
                  icon: Icon(
                    Icons.refresh_rounded,
                    color: palette.primary,
                    size: 19,
                  ),
                ),
                IconButton(
                  tooltip: 'Close',
                  onPressed: () => Navigator.pop(context),
                  icon: const Icon(Icons.close_rounded, color: Colors.white54),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: palette.inputWell,
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: palette.border),
              ),
              child: Column(
                children: [
                  _infoRow(
                    'Active Pool',
                    '$_selectedPoolId ($tokenALabel / $tokenBLabel)',
                  ),
                  if (_walletBalanceEqx != null) ...[
                    const SizedBox(height: 6),
                    _infoRow(
                      'Wallet $tokenALabel Balance',
                      '$_walletBalanceEqx $tokenALabel',
                      color: palette.primary,
                    ),
                  ],
                  if (pool != null) ...[
                    const SizedBox(height: 6),
                    _infoRow(
                      'Pool Reserves',
                      '${EquinoxDexService.formatAtomic(pool.reserveAAtomic)} $tokenALabel • '
                          '${EquinoxDexService.formatAtomic(pool.reserveBAtomic)} $tokenBLabel',
                    ),
                    const SizedBox(height: 6),
                    _infoRow(
                      'Your LP Shares',
                      '$userShares (${pool.providerSharePct.toStringAsFixed(2)}%)',
                      color: const Color(0xFF38BDF8),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(height: 12),
            const Text(
              'Select Preferred Fee Tier',
              style: TextStyle(
                color: ThemePalette.disabledText,
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 6),
            Row(
              children: [
                for (var i = 0; i < tiers.length; i++) ...[
                  if (i > 0) const SizedBox(width: 8),
                  Expanded(
                    child: ChoiceChip(
                      label: Center(
                        child: Text(
                          tiers[i].$2,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      selected: _selectedFeeTierBps == tiers[i].$1,
                      showCheckmark: false,
                      selectedColor: palette.primary.withValues(alpha: 0.18),
                      backgroundColor: palette.inputWell,
                      labelStyle: TextStyle(
                        color: _selectedFeeTierBps == tiers[i].$1
                            ? palette.primary
                            : Colors.white70,
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                      ),
                      side: BorderSide(
                        color: _selectedFeeTierBps == tiers[i].$1
                            ? palette.primary
                            : palette.border,
                      ),
                      onSelected: (_) =>
                          setState(() => _selectedFeeTierBps = tiers[i].$1),
                    ),
                  ),
                ],
              ],
            ),
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _eqxCtrl,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    onChanged: (_) {
                      if (pool != null) _autoFillTokenB(pool);
                    },
                    style: const TextStyle(color: Colors.white),
                    decoration: InputDecoration(
                      labelText: '$tokenALabel Deposit',
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextField(
                    controller: _usdtCtrl,
                    keyboardType: const TextInputType.numberWithOptions(
                      decimal: true,
                    ),
                    style: const TextStyle(color: Colors.white),
                    decoration: InputDecoration(
                      labelText: '$tokenBLabel Deposit',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            ElevatedButton(
              onPressed: _busy ? null : _handleAddLiquidity,
              child: Text(
                _busy ? 'Processing...' : 'Add $tokenALabel + $tokenBLabel Liquidity',
              ),
            ),
            const SizedBox(height: 14),
            Divider(height: 1, color: palette.border),
            const SizedBox(height: 12),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                const Text(
                  'Remove Liquidity',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 13.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                Text(
                  '${_withdrawPct.round()}% ($burnShares shares)',
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w700,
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
            OutlinedButton(
              onPressed: (_busy ||
                      burnShares <= BigInt.zero ||
                      (pool?.providerLpLocked ?? false))
                  ? null
                  : _handleRemoveLiquidity,
              child: Text(
                (pool?.providerLpLocked ?? false)
                    ? 'LP Locked Until Block #${pool!.providerLockUntilHeight}'
                    : burnShares <= BigInt.zero
                        ? 'No LP Shares Available'
                        : 'Remove ${_withdrawPct.round()}% Liquidity',
              ),
            ),
            if (_statusMsg != null) ...[
              const SizedBox(height: 12),
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: (_statusIsError
                          ? const Color(0xFFF43F5E)
                          : const Color(0xFF00E599))
                      .withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(
                    color: (_statusIsError
                            ? const Color(0xFFF43F5E)
                            : const Color(0xFF00E599))
                        .withValues(alpha: 0.45),
                  ),
                ),
                child: Text(
                  _statusMsg!,
                  style: TextStyle(
                    color: _statusIsError
                        ? const Color(0xFFFDA4AF)
                        : const Color(0xFF00E599),
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _infoRow(String label, String value, {Color? color}) {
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
              color: color ?? Colors.white,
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
