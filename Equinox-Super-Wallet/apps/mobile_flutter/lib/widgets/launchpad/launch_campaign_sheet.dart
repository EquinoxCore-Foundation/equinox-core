import 'package:flutter/material.dart';
import '../../services/equinox_launchpad_service.dart';
import '../../services/network_controller.dart';
import '../../services/theme_controller.dart';

class LaunchCampaignSheet extends StatefulWidget {
  const LaunchCampaignSheet({
    super.key,
    required this.palette,
    required this.service,
    required this.initialCampaign,
    required this.userAddress,
    required this.onUpdated,
  });

  final ThemePalette palette;
  final EquinoxLaunchpadService service;
  final LaunchpadCampaign initialCampaign;
  final String userAddress;
  final Future<void> Function() onUpdated;

  @override
  State<LaunchCampaignSheet> createState() => _LaunchCampaignSheetState();
}

class _LaunchCampaignSheetState extends State<LaunchCampaignSheet> {
  final TextEditingController _amountCtrl = TextEditingController(text: '25');
  late LaunchpadCampaign _campaign;
  bool _busy = false;
  String? _statusMsg;
  bool _statusIsError = false;

  @override
  void initState() {
    super.initState();
    _campaign = widget.initialCampaign;
    _refreshCampaign();
  }

  @override
  void dispose() {
    _amountCtrl.dispose();
    super.dispose();
  }

  Future<void> _refreshCampaign() async {
    try {
      final fresh = await widget.service.getLaunchInfo(
        launchId: _campaign.launchId,
        contributor:
            widget.userAddress.isEmpty ? null : widget.userAddress.trim(),
      );
      if (mounted) setState(() => _campaign = fresh);
    } catch (_) {}
  }

  Future<void> _runAction(Future<String> Function() action) async {
    setState(() {
      _busy = true;
      _statusMsg = null;
    });
    try {
      final msg = await action();
      NetworkController.instance.notifyBalanceUpdated();
      await _refreshCampaign();
      await widget.onUpdated();
      if (mounted) {
        setState(() {
          _statusIsError = false;
          _statusMsg = msg;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _statusIsError = true;
          _statusMsg = e.toString();
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final c = _campaign;
    final addr = widget.userAddress.trim();
    final contrib = c.contributor;
    final canContribute =
        (c.status == 'ACTIVE' || c.status == 'UPCOMING') && addr.isNotEmpty;
    final canFinalize = c.status == 'SUCCEEDED';
    final canClaim = c.status == 'FINALIZED' &&
        addr.isNotEmpty &&
        contrib != null &&
        contrib.contributedAtomic > BigInt.zero &&
        contrib.claimedTokensAtomic == BigInt.zero;
    final canRefund = (c.status == 'FAILED' || c.status == 'CANCELLED') &&
        addr.isNotEmpty &&
        contrib != null &&
        contrib.contributedAtomic > BigInt.zero &&
        !contrib.refunded;
    final canCancel = !c.finalized &&
        !c.cancelled &&
        addr.isNotEmpty &&
        addr == c.creator;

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
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '${c.name} (${c.symbol})',
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 17,
                          fontWeight: FontWeight.w800,
                        ),
                      ),
                      Text(
                        '${c.launchId} • ${c.status} • ${c.quoteAsset}',
                        style: TextStyle(
                          color: palette.primary,
                          fontSize: 11.5,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ],
                  ),
                ),
                IconButton(
                  tooltip: 'Refresh launch',
                  onPressed: _busy ? null : _refreshCampaign,
                  icon: Icon(Icons.refresh_rounded, color: palette.primary),
                ),
                IconButton(
                  tooltip: 'Close',
                  onPressed: () => Navigator.pop(context),
                  icon: const Icon(Icons.close_rounded, color: Colors.white54),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: palette.inputWell,
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: palette.border),
              ),
              child: Column(
                children: [
                  _kvRow(
                    'Raised / Hard Cap',
                    '${EquinoxLaunchpadService.formatAtomic(c.totalRaisedAtomic)} / '
                        '${EquinoxLaunchpadService.formatAtomic(c.hardCapAtomic)} ${c.quoteAsset} (${c.progressPercent})',
                    color: palette.primary,
                  ),
                  const SizedBox(height: 6),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(999),
                    child: LinearProgressIndicator(
                      value: c.progressFraction,
                      minHeight: 7,
                      backgroundColor: palette.surface,
                      color: palette.primary,
                    ),
                  ),
                  const SizedBox(height: 8),
                  _kvRow(
                    'Soft Cap / Max Buy Cap',
                    '${EquinoxLaunchpadService.formatAtomic(c.softCapAtomic)} / '
                        '${EquinoxLaunchpadService.formatAtomic(c.maxBuyCapAtomic)} ${c.quoteAsset}',
                  ),
                  const SizedBox(height: 5),
                  _kvRow(
                    'Total Supply / LP Lock',
                    '${EquinoxLaunchpadService.formatAtomic(c.totalSupplyAtomic, decimals: 0)} ${c.symbol} • ${c.lpLockBlocks} blocks',
                  ),
                  if (c.poolId != null && c.poolId!.isNotEmpty) ...[
                    const SizedBox(height: 5),
                    _kvRow(
                      'Seeded AMM DEX Pool',
                      c.poolId!,
                      color: const Color(0xFF00E599),
                    ),
                  ],
                  if (contrib != null) ...[
                    const SizedBox(height: 8),
                    Divider(height: 1, color: palette.border),
                    const SizedBox(height: 8),
                    _kvRow(
                      'Your Contribution',
                      '${EquinoxLaunchpadService.formatAtomic(contrib.contributedAtomic)} ${c.quoteAsset}',
                      color: const Color(0xFF38BDF8),
                    ),
                    const SizedBox(height: 5),
                    _kvRow(
                      'Estimated Allocation',
                      '${EquinoxLaunchpadService.formatAtomic(contrib.estimatedTokensAtomic)} ${c.symbol}',
                    ),
                  ],
                ],
              ),
            ),
            if (c.status == 'ACTIVE' || c.status == 'UPCOMING') ...[
              const SizedBox(height: 14),
              TextField(
                controller: _amountCtrl,
                keyboardType: const TextInputType.numberWithOptions(
                  decimal: true,
                ),
                style: const TextStyle(color: Colors.white),
                decoration: InputDecoration(
                  labelText: 'Contribute (${c.quoteAsset})',
                ),
              ),
              const SizedBox(height: 10),
              ElevatedButton(
                onPressed: (!canContribute || _busy)
                    ? null
                    : () => _runAction(() async {
                          final amt = EquinoxLaunchpadService.decimalToAtomic(
                            _amountCtrl.text,
                          );
                          final res = await widget.service.contribute(
                            launchId: c.launchId,
                            contributor: addr,
                            amountAtomic: amt,
                          );
                          final seeded = res['auto_seeded_pool'] == true;
                          return seeded
                              ? 'Contributed! Hard cap reached & DEX pool ${res['pool_id']} auto-seeded.'
                              : 'Contributed ${_amountCtrl.text.trim()} ${c.quoteAsset} (${res['progress_bps']} bps).';
                        }),
                child: Text(
                  addr.isEmpty
                      ? 'Unlock Wallet to Contribute'
                      : 'Contribute ${c.quoteAsset}',
                ),
              ),
            ],
            if (canFinalize) ...[
              const SizedBox(height: 10),
              ElevatedButton(
                onPressed: _busy
                    ? null
                    : () => _runAction(() async {
                          final updated = await widget.service.finalize(
                            launchId: c.launchId,
                          );
                          return 'Finalized! Seeded AMM Pool ${updated.poolId ?? ''}';
                        }),
                child: const Text('Finalize & Auto-Seed DEX Pool'),
              ),
            ],
            if (canClaim) ...[
              const SizedBox(height: 10),
              ElevatedButton(
                onPressed: _busy
                    ? null
                    : () => _runAction(() async {
                          final res = await widget.service.claimTokens(
                            launchId: c.launchId,
                            contributor: addr,
                          );
                          return 'Claimed ${res['claimed_tokens_atomic']} atomic ${c.symbol}!';
                        }),
                child: Text('Claim ${c.symbol} Tokens'),
              ),
            ],
            if (canRefund) ...[
              const SizedBox(height: 10),
              OutlinedButton(
                onPressed: _busy
                    ? null
                    : () => _runAction(() async {
                          final res = await widget.service.refund(
                            launchId: c.launchId,
                            contributor: addr,
                          );
                          return 'Refunded ${res['refunded_eqx_atomic']} atomic ${c.quoteAsset}';
                        }),
                child: Text('Refund ${c.quoteAsset}'),
              ),
            ],
            if (canCancel) ...[
              const SizedBox(height: 10),
              OutlinedButton(
                onPressed: _busy
                    ? null
                    : () => _runAction(() async {
                          await widget.service.cancel(
                            launchId: c.launchId,
                            creator: addr,
                          );
                          return 'Campaign ${c.launchId} cancelled.';
                        }),
                child: const Text('Cancel Fair Launch'),
              ),
            ],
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

  Widget _kvRow(String label, String value, {Color? color}) {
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
