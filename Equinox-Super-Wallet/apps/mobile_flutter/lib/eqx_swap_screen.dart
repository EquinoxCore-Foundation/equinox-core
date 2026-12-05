import 'dart:async';
import 'package:flutter/material.dart';
import 'services/network_controller.dart';
import 'services/swap_aggregator_service.dart';

/// Full-featured Multi-Coin Swap screen for the Markets/Swap tab
class EqxSwapScreen extends StatefulWidget {
  const EqxSwapScreen({super.key});

  @override
  State<EqxSwapScreen> createState() => _EqxSwapScreenState();
}

class _EqxSwapScreenState extends State<EqxSwapScreen> {
  SwapCoin _fromCoin = SwapAggregatorService.popularCoins[2]; // ETH
  SwapCoin _toCoin = SwapAggregatorService.popularCoins[0]; // EQX
  final TextEditingController _amountCtrl = TextEditingController(text: '1.0');

  SwapQuote? _quote;
  bool _loading = false;
  String? _error;
  Timer? _debounce;

  @override
  void initState() {
    super.initState();
    if (NetworkController.instance.backgroundPollingEnabled) {
      _fetchQuote();
    }
  }

  @override
  void dispose() {
    _amountCtrl.dispose();
    _debounce?.cancel();
    _debounce = null;
    super.dispose();
  }

  void _onAmountChanged(String _) {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 600), _fetchQuote);
  }

  Future<void> _fetchQuote() async {
    final amount = double.tryParse(_amountCtrl.text.trim()) ?? 0;
    if (amount <= 0) {
      setState(() {
        _quote = null;
        _error = null;
      });
      return;
    }
    setState(() {
      _loading = true;
      _error = null;
    });

    try {
      final q = await SwapAggregatorService.getQuote(
        fromSymbol: _fromCoin.symbol,
        toSymbol: _toCoin.symbol,
        amount: amount,
      );
      if (!mounted) return;
      setState(() {
        _quote = q;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.toString();
        _loading = false;
      });
    }
  }

  void _swapDirection() {
    setState(() {
      final tmp = _fromCoin;
      _fromCoin = _toCoin;
      _toCoin = tmp;
      _quote = null;
    });
    _fetchQuote();
  }

  void _selectCoin(bool isFrom) {
    showModalBottomSheet<SwapCoin>(
      context: context,
      backgroundColor: const Color(0xFF0D1117),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(20)),
      ),
      builder: (_) => _CoinPickerSheet(
        exclude: isFrom ? _toCoin : _fromCoin,
      ),
    ).then((coin) {
      if (coin != null && mounted) {
        setState(() {
          if (isFrom) {
            _fromCoin = coin;
          } else {
            _toCoin = coin;
          }
          _quote = null;
        });
        _fetchQuote();
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    return Container(
      color: const Color(0xFF090C12),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 480),
          child: ListView(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 40),
            children: [
              // Header
              const Row(
                children: [
                  Icon(Icons.swap_horiz_rounded,
                      color: Color(0xFF00E5A0), size: 24),
                  SizedBox(width: 10),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Multi-Coin Swap',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: 18,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        Text(
                          'LI.FI • ChangeNOW • Equinox DEX',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: Color(0xFF8A919E),
                            fontSize: 11,
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 20),

              // FROM card
              _buildCoinCard(
                label: 'You Pay',
                coin: _fromCoin,
                isFrom: true,
                showInput: true,
              ),

              // Swap direction button
              Center(
                child: GestureDetector(
                  onTap: _swapDirection,
                  child: Container(
                    margin: const EdgeInsets.symmetric(vertical: 6),
                    width: 40,
                    height: 40,
                    decoration: BoxDecoration(
                      color: const Color(0xFF13151C),
                      shape: BoxShape.circle,
                      border:
                          Border.all(color: const Color(0xFF00E5A0), width: 2),
                    ),
                    child: const Icon(Icons.swap_vert_rounded,
                        color: Color(0xFF00E5A0), size: 22),
                  ),
                ),
              ),

              // TO card
              _buildCoinCard(
                label: 'You Receive',
                coin: _toCoin,
                isFrom: false,
                showInput: false,
              ),

              const SizedBox(height: 16),

              // Quote details
              if (_loading)
                const Padding(
                  padding: EdgeInsets.symmetric(vertical: 16),
                  child: Center(
                    child: SizedBox(
                      width: 22,
                      height: 22,
                      child: CircularProgressIndicator(
                          strokeWidth: 2.5, color: Color(0xFF00E5A0)),
                    ),
                  ),
                )
              else if (_error != null)
                _buildInfoBox(
                  'Quote Error',
                  _error!,
                  Colors.redAccent,
                )
              else if (_quote != null)
                _buildQuoteCard(_quote!),

              const SizedBox(height: 8),
              const Text(
                'Quote preview only. This screen cannot submit a swap; no funds have moved.',
                style: TextStyle(color: Color(0xFFF59E0B), fontSize: 12),
              ),
              const SizedBox(height: 16),

              ElevatedButton(
                onPressed: null,
                style: ElevatedButton.styleFrom(
                  backgroundColor: const Color(0xFF00E5A0),
                  foregroundColor: const Color(0xFF08090C),
                  disabledBackgroundColor:
                      const Color(0xFF00E5A0).withValues(alpha: 0.3),
                  padding: const EdgeInsets.symmetric(vertical: 16),
                  shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(16)),
                ),
                child: Text(
                  _quote != null && !_loading
                      ? 'Swap unavailable — preview only'
                      : 'Enter Amount to Get Quote',
                  style: const TextStyle(
                      fontWeight: FontWeight.w800, fontSize: 15),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildCoinCard({
    required String label,
    required SwapCoin coin,
    required bool isFrom,
    required bool showInput,
  }) {
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: const Color(0xFF13151C),
        borderRadius: BorderRadius.circular(20),
        border: Border.all(color: Colors.white.withValues(alpha: 0.06)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label,
              style: const TextStyle(color: Color(0xFF8A919E), fontSize: 12)),
          const SizedBox(height: 10),
          Row(
            children: [
              GestureDetector(
                onTap: () => _selectCoin(isFrom),
                child: Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                  decoration: BoxDecoration(
                    color: const Color(0xFF08090C),
                    borderRadius: BorderRadius.circular(14),
                    border:
                        Border.all(color: Colors.white.withValues(alpha: 0.08)),
                  ),
                  child: Row(
                    children: [
                      Container(
                        width: 28,
                        height: 28,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          color: _coinColor(coin.symbol).withValues(alpha: 0.2),
                        ),
                        alignment: Alignment.center,
                        child: Text(
                          coin.symbol.length > 3
                              ? coin.symbol.substring(0, 3)
                              : coin.symbol,
                          style: TextStyle(
                            color: _coinColor(coin.symbol),
                            fontSize: 9,
                            fontWeight: FontWeight.w900,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(coin.symbol,
                          style: const TextStyle(
                              color: Colors.white,
                              fontSize: 16,
                              fontWeight: FontWeight.w700)),
                      const SizedBox(width: 4),
                      const Icon(Icons.keyboard_arrow_down_rounded,
                          color: Colors.white54, size: 18),
                    ],
                  ),
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: showInput
                    ? TextField(
                        controller: _amountCtrl,
                        keyboardType: const TextInputType.numberWithOptions(
                            decimal: true),
                        onChanged: _onAmountChanged,
                        textAlign: TextAlign.right,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                        ),
                        decoration: const InputDecoration(
                          border: InputBorder.none,
                          hintText: '0.0',
                          hintStyle:
                              TextStyle(color: Colors.white24, fontSize: 22),
                        ),
                      )
                    : Text(
                        _quote != null
                            ? _quote!.estimatedOutput.toStringAsFixed(6)
                            : '—',
                        textAlign: TextAlign.right,
                        style: TextStyle(
                          color: _quote != null
                              ? const Color(0xFF00E5A0)
                              : Colors.white24,
                          fontSize: 22,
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

  Widget _buildQuoteCard(SwapQuote q) {
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: const Color(0xFF13151C),
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: Colors.white.withValues(alpha: 0.06)),
      ),
      child: Column(
        children: [
          // Provider badge
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Row(
                children: [
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                    decoration: BoxDecoration(
                      color: _providerColor(q.provider).withValues(alpha: 0.16),
                      borderRadius: BorderRadius.circular(8),
                      border: Border.all(
                          color: _providerColor(q.provider)
                              .withValues(alpha: 0.5)),
                    ),
                    child: Text(
                      q.providerLabel,
                      style: TextStyle(
                        color: _providerColor(q.provider),
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 6, vertical: 3),
                      decoration: BoxDecoration(
                        color: const Color(0xFFF59E0B).withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(6),
                      ),
                      child: Text(q.isLive ? 'Live quote' : 'Preview',
                          style: TextStyle(
                              color: Color(0xFFF59E0B),
                              fontSize: 9,
                              fontWeight: FontWeight.w700)),
                  ),
                ],
              ),
              Text(
                q.estimatedTime,
                style: const TextStyle(
                    color: Colors.white70,
                    fontSize: 12,
                    fontWeight: FontWeight.w600),
              ),
            ],
          ),
          if (q.isLive) ...[
            const SizedBox(height: 8),
            const Text(
              'Live provider estimate only — no swap has been submitted.',
              style: TextStyle(color: Color(0xFFF59E0B), fontSize: 11),
            ),
          ],
          const SizedBox(height: 12),
          _quoteRow('Rate',
              '1 ${q.fromSymbol} ≈ ${(q.estimatedOutput / q.inputAmount).toStringAsFixed(6)} ${q.toSymbol}'),
          const SizedBox(height: 6),
          _quoteRow(
            q.platformFeePct > 0 ? 'Configured fee estimate' : 'Provider fee',
            q.platformFeePct > 0
                ? '${q.platformFeePct.toStringAsFixed(2)}% (${q.platformFeeAmount.toStringAsFixed(6)} ${q.fromSymbol})'
                : 'Not available in this quote',
          ),
          const SizedBox(height: 6),
          _quoteRow('Route', q.routeDescription),
        ],
      ),
    );
  }

  Widget _quoteRow(String label, String value) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        Text(label,
            style: const TextStyle(color: Colors.white54, fontSize: 12)),
        Flexible(
          child: Text(value,
              textAlign: TextAlign.right,
              style: const TextStyle(
                  color: Colors.white,
                  fontSize: 12,
                  fontWeight: FontWeight.w500)),
        ),
      ],
    );
  }

  Widget _buildInfoBox(String title, String msg, Color color) {
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: color.withValues(alpha: 0.5)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(title,
              style: TextStyle(
                  color: color, fontSize: 13, fontWeight: FontWeight.w700)),
          const SizedBox(height: 4),
          Text(msg, style: TextStyle(color: color, fontSize: 11)),
        ],
      ),
    );
  }

  Color _providerColor(SwapProvider p) {
    switch (p) {
      case SwapProvider.lifi:
        return const Color(0xFF38BDF8);
      case SwapProvider.changeNow:
        return const Color(0xFF8B5CF6);
      case SwapProvider.equinoxDex:
        return const Color(0xFF00E5A0);
      case SwapProvider.preview:
        return const Color(0xFFF59E0B);
    }
  }

  Color _coinColor(String sym) {
    switch (sym) {
      case 'EQX':
        return const Color(0xFFF5B731);
      case 'BTC':
        return const Color(0xFFF7931A);
      case 'ETH':
        return const Color(0xFF627EEA);
      case 'SOL':
        return const Color(0xFF14F195);
      case 'BNB':
        return const Color(0xFFF3BA2F);
      case 'USDT':
        return const Color(0xFF26A17B);
      case 'USDC':
        return const Color(0xFF2775CA);
      case 'TRX':
        return const Color(0xFFEF0027);
      default:
        return const Color(0xFF00D68F);
    }
  }
}

/// Bottom-sheet coin picker
class _CoinPickerSheet extends StatelessWidget {
  final SwapCoin exclude;

  const _CoinPickerSheet({required this.exclude});

  @override
  Widget build(BuildContext context) {
    final coins = SwapAggregatorService.popularCoins
        .where((c) => c.symbol != exclude.symbol)
        .toList();
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 24),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Center(
            child: Container(
              width: 40,
              height: 4,
              decoration: BoxDecoration(
                  color: Colors.white24,
                  borderRadius: BorderRadius.circular(10)),
            ),
          ),
          const SizedBox(height: 14),
          const Text('Select Coin',
              style: TextStyle(
                  color: Colors.white,
                  fontSize: 16,
                  fontWeight: FontWeight.w700)),
          const SizedBox(height: 14),
          Flexible(
            child: ListView.builder(
              shrinkWrap: true,
              itemCount: coins.length,
              itemBuilder: (ctx, i) {
                final c = coins[i];
                return ListTile(
                  contentPadding: EdgeInsets.zero,
                  leading: CircleAvatar(
                    radius: 18,
                    backgroundColor: const Color(0xFF1E222D),
                    child: Text(c.symbol,
                        style: const TextStyle(
                            color: Colors.amber,
                            fontSize: 10,
                            fontWeight: FontWeight.w800)),
                  ),
                  title: Text(c.symbol,
                      style: const TextStyle(
                          color: Colors.white,
                          fontWeight: FontWeight.w700,
                          fontSize: 14)),
                  subtitle: Text(c.name,
                      style:
                          const TextStyle(color: Colors.white54, fontSize: 12)),
                  onTap: () => Navigator.pop(ctx, c),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
