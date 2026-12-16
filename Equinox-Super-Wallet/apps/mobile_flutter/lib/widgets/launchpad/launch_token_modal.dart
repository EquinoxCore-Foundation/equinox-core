import 'package:flutter/material.dart';
import '../../services/equinox_launchpad_service.dart';
import '../../services/network_controller.dart';
import '../../services/theme_controller.dart';

/// Uniswap v4-inspired "Launch a Token" modal with 2 mode cards:
/// 1) Fair Auction (`custom_fair_auction`)
/// 2) Instant Launch (`instant_community`)
class LaunchTokenModal extends StatefulWidget {
  const LaunchTokenModal({
    super.key,
    required this.palette,
    required this.service,
    required this.creatorAddress,
    required this.isTestnet,
    required this.onLaunched,
  });

  final ThemePalette palette;
  final EquinoxLaunchpadService service;
  final String creatorAddress;
  final bool isTestnet;
  final Future<void> Function(LaunchpadCampaign created) onLaunched;

  @override
  State<LaunchTokenModal> createState() => _LaunchTokenModalState();
}

class _LaunchTokenModalState extends State<LaunchTokenModal> {
  String _mode = 'custom_fair_auction';
  String _quoteAsset = 'tEQX';
  bool _submitting = false;
  String? _error;

  final TextEditingController _nameCtrl = TextEditingController();
  final TextEditingController _symbolCtrl = TextEditingController();
  final TextEditingController _supplyCtrl =
      TextEditingController(text: '1000000');
  final TextEditingController _softCapCtrl =
      TextEditingController(text: '100');
  final TextEditingController _hardCapCtrl =
      TextEditingController(text: '500');
  final TextEditingController _perWalletCapCtrl =
      TextEditingController(text: '150');
  final TextEditingController _lpLockCtrl = TextEditingController(text: '250');
  final TextEditingController _durationHoursCtrl =
      TextEditingController(text: '24');
  final TextEditingController _vestingDaysCtrl =
      TextEditingController(text: '30');
  final TextEditingController _initialLiqCtrl =
      TextEditingController(text: '250');
  final TextEditingController _creatorFeeCtrl =
      TextEditingController(text: '');
  final TextEditingController _builderFeeCtrl =
      TextEditingController(text: '');

  @override
  void dispose() {
    _nameCtrl.dispose();
    _symbolCtrl.dispose();
    _supplyCtrl.dispose();
    _softCapCtrl.dispose();
    _hardCapCtrl.dispose();
    _perWalletCapCtrl.dispose();
    _lpLockCtrl.dispose();
    _durationHoursCtrl.dispose();
    _vestingDaysCtrl.dispose();
    _initialLiqCtrl.dispose();
    _creatorFeeCtrl.dispose();
    _builderFeeCtrl.dispose();
    super.dispose();
  }

  void _applyInstantDefaultPreset() {
    setState(() {
      _quoteAsset = 'tEQX';
      _supplyCtrl.text = '1000000';
      _lpLockCtrl.text = '250';
      _initialLiqCtrl.text = '250';
      _creatorFeeCtrl.text = '50';
      _builderFeeCtrl.text = '25';
    });
  }

  Future<void> _submit() async {
    final name = _nameCtrl.text.trim();
    final symbol = _symbolCtrl.text.trim().toUpperCase();
    if (name.isEmpty || symbol.isEmpty) {
      setState(() => _error = 'Please enter Project Name and Ticker.');
      return;
    }
    if (widget.creatorAddress.trim().isEmpty) {
      setState(() => _error = 'Unlock your wallet vault before launching.');
      return;
    }

    setState(() {
      _submitting = true;
      _error = null;
    });

    try {
      final totalSupply = EquinoxLaunchpadService.decimalToAtomic(
        _supplyCtrl.text,
      );
      final lpLockBlocks = int.tryParse(_lpLockCtrl.text.trim()) ?? 250;

      final LaunchpadCampaign created;
      if (_mode == 'instant_community') {
        created = await widget.service.createLaunch(
          mode: 'instant_community',
          quoteAsset: _quoteAsset,
          name: name,
          symbol: symbol,
          creator: widget.creatorAddress,
          totalSupplyAtomic: totalSupply,
          lpAllocationAtomic: totalSupply,
          lpLockBlocks: lpLockBlocks,
          creatorFeeBps: int.tryParse(_creatorFeeCtrl.text.trim()) ?? 0,
          builderFeeBps: int.tryParse(_builderFeeCtrl.text.trim()) ?? 0,
          initialEqxLiquidityAtomic: EquinoxLaunchpadService.decimalToAtomic(
            _initialLiqCtrl.text,
          ),
        );
      } else {
        final saleAlloc = (totalSupply * BigInt.from(70)) ~/ BigInt.from(100);
        final lpAlloc = totalSupply - saleAlloc;
        final hours = int.tryParse(_durationHoursCtrl.text.trim()) ?? 24;
        final vestingDays =
            (int.tryParse(_vestingDaysCtrl.text.trim()) ?? 30).clamp(30, 3650);
        created = await widget.service.createLaunch(
          mode: 'custom_fair_auction',
          quoteAsset: _quoteAsset,
          name: name,
          symbol: symbol,
          creator: widget.creatorAddress,
          totalSupplyAtomic: totalSupply,
          saleAllocationAtomic: saleAlloc,
          lpAllocationAtomic: lpAlloc,
          softCapAtomic:
              EquinoxLaunchpadService.decimalToAtomic(_softCapCtrl.text),
          hardCapAtomic:
              EquinoxLaunchpadService.decimalToAtomic(_hardCapCtrl.text),
          maxBuyCapAtomic:
              EquinoxLaunchpadService.decimalToAtomic(_perWalletCapCtrl.text),
          lpLockBlocks: lpLockBlocks,
          durationSecs: hours * 3600,
          vestingLockSecs: vestingDays * 86400,
        );
      }

      NetworkController.instance.notifyBalanceUpdated();
      if (!mounted) return;
      Navigator.pop(context);
      await widget.onLaunched(created);
    } catch (e) {
      if (mounted) {
        setState(() {
          _submitting = false;
          _error = e.toString();
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final isInstant = _mode == 'instant_community';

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
                Icon(
                  Icons.rocket_launch_rounded,
                  color: palette.primary,
                  size: 21,
                ),
                const SizedBox(width: 8),
                const Expanded(
                  child: Text(
                    'Launch a Token',
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 17.5,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
                IconButton(
                  tooltip: 'Close',
                  onPressed: () => Navigator.pop(context),
                  icon: const Icon(Icons.close_rounded, color: Colors.white54),
                ),
              ],
            ),
            const SizedBox(height: 10),
            // Uniswap v4-style 2 Launch Mode Cards
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: _modeCard(
                    palette: palette,
                    selected: !isInstant,
                    title: 'Fair Auction',
                    badge: '30D VESTING',
                    subtitle:
                        'Uniform clearing price, Per-Wallet Cap & auto-seeded 90 bps DEX pool.',
                    icon: Icons.gavel_rounded,
                    accent: palette.primary,
                    onTap: () =>
                        setState(() => _mode = 'custom_fair_auction'),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _modeCard(
                    palette: palette,
                    selected: isInstant,
                    title: 'Instant Launch',
                    badge: 'INSTANT POOL',
                    subtitle:
                        'Immediate 90 bps AMM pool, locked LP & creator/builder fees.',
                    icon: Icons.bolt_rounded,
                    accent: const Color(0xFF38BDF8),
                    onTap: () => setState(() => _mode = 'instant_community'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 14),
            Row(
              children: [
                const Text(
                  'Quote Asset:',
                  style: TextStyle(color: Colors.white70, fontSize: 12),
                ),
                const SizedBox(width: 10),
                for (final asset in const ['tEQX', 'tUSDT']) ...[
                  ChoiceChip(
                    label: Text(asset),
                    selected: _quoteAsset == asset,
                    showCheckmark: false,
                    selectedColor: palette.primary.withValues(alpha: 0.18),
                    backgroundColor: palette.inputWell,
                    labelStyle: TextStyle(
                      color: _quoteAsset == asset
                          ? palette.primary
                          : Colors.white70,
                      fontWeight: FontWeight.w700,
                    ),
                    side: BorderSide(
                      color: _quoteAsset == asset
                          ? palette.primary
                          : palette.border,
                    ),
                    onSelected: (_) => setState(() => _quoteAsset = asset),
                  ),
                  const SizedBox(width: 8),
                ],
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _nameCtrl,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(
                      labelText: 'Project Name',
                      hintText: 'e.g. Equinox AI',
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextField(
                    controller: _symbolCtrl,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(
                      labelText: 'Ticker',
                      hintText: 'e.g. EQAI',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _supplyCtrl,
                    keyboardType: TextInputType.number,
                    style: const TextStyle(color: Colors.white),
                    decoration: const InputDecoration(labelText: 'Total Supply'),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextField(
                    controller: _lpLockCtrl,
                    keyboardType: TextInputType.number,
                    style: const TextStyle(color: Colors.white),
                    decoration:
                        const InputDecoration(labelText: 'LP Lock (Blocks)'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            if (!isInstant) ...[
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _softCapCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: InputDecoration(
                        labelText: 'Soft Cap ($_quoteAsset)',
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: TextField(
                      controller: _hardCapCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: InputDecoration(
                        labelText: 'Hard Cap ($_quoteAsset)',
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _perWalletCapCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: const InputDecoration(
                        labelText: 'Per-Wallet Cap',
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: TextField(
                      controller: _durationHoursCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: const InputDecoration(
                        labelText: 'Duration (Hours)',
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              TextField(
                controller: _vestingDaysCtrl,
                keyboardType: TextInputType.number,
                style: const TextStyle(color: Colors.white),
                decoration: const InputDecoration(
                  labelText: 'Vesting Lock (Days, min 30)',
                  hintText: '30',
                ),
              ),
            ] else ...[
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  const Flexible(
                    child: Text(
                      'Preset: 1M Supply • 250 Liq • 250 Blk Lock',
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: ThemePalette.disabledText,
                        fontSize: 11,
                      ),
                    ),
                  ),
                  TextButton(
                    onPressed: _applyInstantDefaultPreset,
                    child: Text(
                      'Default Preset',
                      style: TextStyle(
                        color: palette.primary,
                        fontSize: 11.5,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                ],
              ),
              TextField(
                controller: _initialLiqCtrl,
                keyboardType: TextInputType.number,
                style: const TextStyle(color: Colors.white),
                decoration: InputDecoration(
                  labelText: 'Initial $_quoteAsset Liquidity',
                ),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _creatorFeeCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: const InputDecoration(
                        labelText: 'Creator Fee (bps, opt)',
                        hintText: '0',
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: TextField(
                      controller: _builderFeeCtrl,
                      keyboardType: TextInputType.number,
                      style: const TextStyle(color: Colors.white),
                      decoration: const InputDecoration(
                        labelText: 'Builder Fee (bps, opt)',
                        hintText: '0',
                      ),
                    ),
                  ),
                ],
              ),
            ],
            if (_error != null) ...[
              const SizedBox(height: 10),
              Text(
                _error!,
                style: const TextStyle(color: Color(0xFFFDA4AF), fontSize: 12),
              ),
            ],
            const SizedBox(height: 14),
            ElevatedButton(
              onPressed: (!widget.isTestnet || _submitting) ? null : _submit,
              child: Text(
                _submitting
                    ? 'Creating Launch...'
                    : widget.isTestnet
                        ? (isInstant
                            ? 'Deploy Instant Launch'
                            : 'Deploy Fair Auction')
                        : 'Switch to Testnet (9333) to Launch',
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _modeCard({
    required ThemePalette palette,
    required bool selected,
    required String title,
    required String badge,
    required String subtitle,
    required IconData icon,
    required Color accent,
    required VoidCallback onTap,
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(16),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 160),
        padding: const EdgeInsets.all(13),
        decoration: BoxDecoration(
          color: selected
              ? accent.withValues(alpha: 0.12)
              : palette.inputWell,
          borderRadius: BorderRadius.circular(16),
          border: Border.all(
            color: selected ? accent : palette.border,
            width: selected ? 1.5 : 1,
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Icon(icon, color: accent, size: 19),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 6,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: accent.withValues(alpha: 0.15),
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Text(
                    badge,
                    style: TextStyle(
                      color: accent,
                      fontSize: 8.5,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              title,
              style: const TextStyle(
                color: Colors.white,
                fontSize: 13.5,
                fontWeight: FontWeight.w800,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              subtitle,
              style: const TextStyle(
                color: ThemePalette.disabledText,
                fontSize: 10.5,
                height: 1.35,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
