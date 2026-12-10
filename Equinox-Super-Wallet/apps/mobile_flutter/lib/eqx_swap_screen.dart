import 'dart:async';
import 'package:flutter/material.dart';
import 'package:forui/forui.dart';
import 'services/network_controller.dart';
import 'services/swap_aggregator_service.dart';
import 'services/theme_controller.dart';
import 'widgets/network_switcher_pill.dart';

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
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<SwapCoin>(
      context: context,
      backgroundColor: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
        side: BorderSide(color: palette.border),
      ),
      builder: (_) => _CoinPickerSheet(
        palette: palette,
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
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        return FTheme(
          data: buildEqxForuiTheme(palette),
          child: ColoredBox(
            color: palette.background,
            child: Stack(
              children: [
                Positioned(
                  top: -90,
                  right: -70,
                  child: IgnorePointer(
                    child: Container(
                      width: 260,
                      height: 260,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: RadialGradient(
                          colors: [
                            palette.primary.withValues(alpha: 0.12),
                            Colors.transparent,
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                Positioned(
                  top: 220,
                  left: -100,
                  child: IgnorePointer(
                    child: Container(
                      width: 220,
                      height: 220,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: RadialGradient(
                          colors: [
                            palette.accent.withValues(alpha: 0.06),
                            Colors.transparent,
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 480),
                    child: ListView(
                      padding: const EdgeInsets.fromLTRB(20, 24, 20, 24),
                      children: [
                        ListenableBuilder(
                          listenable: NetworkController.instance,
                          builder: (_, __) =>
                              NetworkController.instance.config.isTestnet
                                  ? const Padding(
                                      padding: EdgeInsets.only(bottom: 14),
                                      child: TestnetModeBanner(),
                                    )
                                  : const SizedBox.shrink(),
                        ),
                        // Obsidian Terminal Header Card
                        Container(
                          padding: const EdgeInsets.all(16),
                          decoration: eqxElevatedCardDecoration(
                            palette,
                            radius: 20,
                          ),
                          child: Row(
                            children: [
                              Container(
                                width: 42,
                                height: 42,
                                decoration: BoxDecoration(
                                  gradient: LinearGradient(
                                    begin: Alignment.topLeft,
                                    end: Alignment.bottomRight,
                                    colors: [
                                      palette.primary.withValues(alpha: 0.24),
                                      palette.primary.withValues(alpha: 0.06),
                                    ],
                                  ),
                                  borderRadius: BorderRadius.circular(13),
                                  border: Border.all(
                                    color:
                                        palette.primary.withValues(alpha: 0.42),
                                  ),
                                  boxShadow: [
                                    BoxShadow(
                                      color: palette.primary
                                          .withValues(alpha: 0.18),
                                      blurRadius: 12,
                                    ),
                                  ],
                                ),
                                child: Icon(
                                  Icons.swap_horiz_rounded,
                                  color: palette.primary,
                                  size: 22,
                                ),
                              ),
                              const SizedBox(width: 12),
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    const Text(
                                      'Multi-Coin Swap',
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: TextStyle(
                                        color: Colors.white,
                                        fontSize: 18.5,
                                        fontWeight: FontWeight.w800,
                                        letterSpacing: -0.3,
                                      ),
                                    ),
                                    const SizedBox(height: 3),
                                    Text(
                                      'LI.FI • ChangeNOW • Equinox DEX',
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: const TextStyle(
                                        color: ThemePalette.disabledText,
                                        fontSize: 11.5,
                                        fontWeight: FontWeight.w500,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              const SizedBox(width: 8),
                              Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 10,
                                  vertical: 5,
                                ),
                                decoration: BoxDecoration(
                                  color:
                                      palette.primary.withValues(alpha: 0.12),
                                  borderRadius: BorderRadius.circular(999),
                                  border: Border.all(
                                    color:
                                        palette.primary.withValues(alpha: 0.35),
                                  ),
                                ),
                                child: Row(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    Container(
                                      width: 6,
                                      height: 6,
                                      decoration: BoxDecoration(
                                        color: palette.primary,
                                        shape: BoxShape.circle,
                                        boxShadow: [
                                          BoxShadow(
                                            color: palette.primary
                                                .withValues(alpha: 0.7),
                                            blurRadius: 6,
                                          ),
                                        ],
                                      ),
                                    ),
                                    const SizedBox(width: 6),
                                    Text(
                                      '3 ROUTES',
                                      style: TextStyle(
                                        color: palette.primary,
                                        fontSize: 10,
                                        fontWeight: FontWeight.w800,
                                        letterSpacing: 0.5,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: 16),

                  // Floating Glassmorphic Pro Swap Terminal Card
                  ClipRRect(
                    borderRadius: BorderRadius.circular(22),
                    child: Container(
                      decoration: eqxElevatedCardDecoration(
                        palette,
                        radius: 22,
                      ),
                      child: Stack(
                        children: [
                          Positioned(
                            top: -70,
                            right: -50,
                            child: IgnorePointer(
                              child: Container(
                                width: 190,
                                height: 190,
                                decoration: BoxDecoration(
                                  shape: BoxShape.circle,
                                  gradient: RadialGradient(
                                    colors: [
                                      palette.primary.withValues(alpha: 0.11),
                                      Colors.transparent,
                                    ],
                                  ),
                                ),
                              ),
                            ),
                          ),
                          Padding(
                            padding: const EdgeInsets.all(16),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                _buildCoinCard(
                                  palette: palette,
                                  label: 'You Pay',
                                  coin: _fromCoin,
                                  isFrom: true,
                                  showInput: true,
                                ),
                                Transform.translate(
                                  offset: const Offset(0, 0),
                                  child: Padding(
                                    padding:
                                        const EdgeInsets.symmetric(vertical: 8),
                                    child: Center(
                                      child: EqxHoverSurface(
                                        borderRadius: BorderRadius.circular(22),
                                        onTap: _swapDirection,
                                        builder: (context, hovered) =>
                                            Container(
                                          width: 42,
                                          height: 42,
                                          decoration: BoxDecoration(
                                            gradient: LinearGradient(
                                              begin: Alignment.topLeft,
                                              end: Alignment.bottomRight,
                                              colors: [
                                                palette.raisedSurface,
                                                palette.inputWell,
                                              ],
                                            ),
                                            shape: BoxShape.circle,
                                            border: Border.all(
                                              color: palette.primary.withValues(
                                                alpha: hovered ? 0.95 : 0.65,
                                              ),
                                              width: 1.5,
                                            ),
                                            boxShadow: [
                                              BoxShadow(
                                                color: palette.primary
                                                    .withValues(
                                                  alpha: hovered ? 0.36 : 0.22,
                                                ),
                                                blurRadius: hovered ? 16 : 10,
                                              ),
                                            ],
                                          ),
                                          child: Icon(
                                            Icons.swap_vert_rounded,
                                            color: palette.primary,
                                            size: 21,
                                          ),
                                        ),
                                      ),
                                    ),
                                  ),
                                ),
                                _buildCoinCard(
                                  palette: palette,
                                  label: 'You Receive',
                                  coin: _toCoin,
                                  isFrom: false,
                                  showInput: false,
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),

                  const SizedBox(height: 16),

                  // Quote details
                  if (_loading)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 16),
                      child: Center(
                        child: SizedBox(
                          width: 22,
                          height: 22,
                          child: CircularProgressIndicator(
                            strokeWidth: 2.5,
                            color: palette.primary,
                          ),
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
                    _buildQuoteCard(palette, _quote!),

                  const SizedBox(height: 12),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 9,
                    ),
                    decoration: BoxDecoration(
                      color: const Color(0xFFF59E0B).withValues(alpha: 0.08),
                      borderRadius: BorderRadius.circular(11),
                      border: Border.all(
                        color: const Color(0xFFF59E0B).withValues(alpha: 0.24),
                      ),
                    ),
                    child: const Row(
                      children: [
                        Icon(
                          Icons.info_outline_rounded,
                          color: Color(0xFFF59E0B),
                          size: 15,
                        ),
                        SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            'Quote preview only. This screen cannot submit a swap; no funds have moved.',
                            style: TextStyle(
                              color: Color(0xFFFBBF24),
                              fontSize: 11.5,
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),

                  // Keep ElevatedButton for transaction_preview_audit_test compatibility
                  // while using muted slate surface + crisp border + soft-silver text.
                  ElevatedButton(
                    onPressed: null,
                    style: ButtonStyle(
                      backgroundColor: WidgetStateProperty.resolveWith((states) {
                        if (states.contains(WidgetState.disabled)) {
                          return ThemePalette.disabledSurface;
                        }
                        return palette.primary;
                      }),
                      foregroundColor: WidgetStateProperty.resolveWith((states) {
                        if (states.contains(WidgetState.disabled)) {
                          return const Color(0xFFCBD5E1);
                        }
                        return palette.onPrimary;
                      }),
                      overlayColor:
                          const WidgetStatePropertyAll(Colors.transparent),
                      side: WidgetStateProperty.resolveWith((states) {
                        if (states.contains(WidgetState.disabled)) {
                          return const BorderSide(
                            color: ThemePalette.disabledBorder,
                          );
                        }
                        return BorderSide.none;
                      }),
                      elevation: const WidgetStatePropertyAll(0),
                      padding: const WidgetStatePropertyAll(
                        EdgeInsets.symmetric(vertical: 16),
                      ),
                      shape: const WidgetStatePropertyAll(
                        RoundedRectangleBorder(
                          borderRadius: BorderRadius.all(Radius.circular(14)),
                        ),
                      ),
                    ),
                    child: Text(
                      _quote != null && !_loading
                          ? 'Swap unavailable — preview only'
                          : 'Enter Amount to Get Quote',
                      style: const TextStyle(
                        color: Color(0xFFCBD5E1),
                        fontWeight: FontWeight.w700,
                        fontSize: 14.5,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    ),
  );
      },
    );
  }

  Widget _buildCoinCard({
    required ThemePalette palette,
    required String label,
    required SwapCoin coin,
    required bool isFrom,
    required bool showInput,
  }) {
    final cColor = _coinColor(coin.symbol);
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: palette.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(
                label,
                style: const TextStyle(
                  color: Color(0xFF94A3B8),
                  fontSize: 11.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              Text(
                coin.name,
                style: const TextStyle(
                  color: Color(0xFF64748B),
                  fontSize: 10.5,
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              EqxHoverSurface(
                borderRadius: BorderRadius.circular(14),
                onTap: () => _selectCoin(isFrom),
                builder: (context, hovered) => Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 11, vertical: 8),
                  decoration: BoxDecoration(
                    color: hovered ? palette.raisedSurface : palette.surface,
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(
                      color: hovered
                          ? Colors.white.withValues(alpha: 0.18)
                          : palette.border,
                    ),
                  ),
                  child: Row(
                    children: [
                      Container(
                        width: 28,
                        height: 28,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          color: cColor.withValues(alpha: 0.18),
                          border: Border.all(
                            color: cColor.withValues(alpha: 0.45),
                          ),
                        ),
                        alignment: Alignment.center,
                        child: Text(
                          coin.symbol.length > 3
                              ? coin.symbol.substring(0, 3)
                              : coin.symbol,
                          style: TextStyle(
                            color: cColor,
                            fontSize: 9,
                            fontWeight: FontWeight.w900,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        coin.symbol,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 15.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(width: 4),
                      const Icon(
                        Icons.keyboard_arrow_down_rounded,
                        color: Colors.white54,
                        size: 18,
                      ),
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
                          decimal: true,
                        ),
                        onChanged: _onAmountChanged,
                        textAlign: TextAlign.right,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                        decoration: InputDecoration(
                          filled: false,
                          border: InputBorder.none,
                          enabledBorder: InputBorder.none,
                          focusedBorder: UnderlineInputBorder(
                            borderSide: BorderSide(
                              color: palette.primary,
                              width: 1.5,
                            ),
                          ),
                          contentPadding: EdgeInsets.zero,
                          hintText: '0.0',
                          hintStyle: const TextStyle(
                            color: Colors.white24,
                            fontSize: 22,
                          ),
                        ),
                      )
                    : Text(
                        _quote != null
                            ? _quote!.estimatedOutput.toStringAsFixed(6)
                            : '—',
                        textAlign: TextAlign.right,
                        style: TextStyle(
                          color: _quote != null
                              ? palette.primary
                              : Colors.white24,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildQuoteCard(ThemePalette palette, SwapQuote q) {
    final pColor = _providerColor(q.provider);
    return Container(
      padding: const EdgeInsets.all(16),
      decoration: eqxElevatedCardDecoration(palette, radius: 18),
      child: Column(
        children: [
          // Single clean status badge for preview; provider + live badge when live
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Row(
                children: [
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 9, vertical: 4),
                    decoration: BoxDecoration(
                      color: pColor.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(999),
                      border: Border.all(
                        color: pColor.withValues(alpha: 0.45),
                      ),
                    ),
                    child: Text(
                      q.providerLabel,
                      style: TextStyle(
                        color: pColor,
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                  if (q.isLive) ...[
                    const SizedBox(width: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 3,
                      ),
                      decoration: BoxDecoration(
                        color: const Color(0xFF00E599).withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(999),
                      ),
                      child: const Text(
                        'Live quote',
                        style: TextStyle(
                          color: Color(0xFF00E599),
                          fontSize: 9.5,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                  ],
                ],
              ),
              Text(
                q.estimatedTime,
                style: const TextStyle(
                  color: Color(0xFFCBD5E1),
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                  fontFamily: 'monospace',
                ),
              ),
            ],
          ),
          if (q.isLive) ...[
            const SizedBox(height: 8),
            const Align(
              alignment: Alignment.centerLeft,
              child: Text(
                'Live provider estimate only — no swap has been submitted.',
                style: TextStyle(color: Color(0xFFF59E0B), fontSize: 11),
              ),
            ),
          ],
          const SizedBox(height: 12),
          Divider(height: 1, color: palette.border),
          const SizedBox(height: 12),
          _quoteRow(
            'Rate',
            '1 ${q.fromSymbol} ≈ ${(q.estimatedOutput / q.inputAmount).toStringAsFixed(6)} ${q.toSymbol}',
          ),
          const SizedBox(height: 8),
          _quoteRow(
            q.platformFeePct > 0 ? 'Configured fee estimate' : 'Provider fee',
            q.platformFeePct > 0
                ? '${q.platformFeePct.toStringAsFixed(2)}% (${q.platformFeeAmount.toStringAsFixed(6)} ${q.fromSymbol})'
                : 'Not available in this quote',
          ),
          const SizedBox(height: 8),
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

  Color _coinColor(String sym) => _swapCoinColor(sym);
}

Color _swapCoinColor(String sym) {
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
      return const Color(0xFF00E599);
  }
}

/// Bottom-sheet coin picker
class _CoinPickerSheet extends StatelessWidget {
  final ThemePalette palette;
  final SwapCoin exclude;

  const _CoinPickerSheet({
    required this.palette,
    required this.exclude,
  });

  @override
  Widget build(BuildContext context) {
    final coins = SwapAggregatorService.popularCoins
        .where((c) => c.symbol != exclude.symbol)
        .toList();
    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [palette.cardGradientTop, palette.cardGradientBottom],
        ),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(22)),
      ),
      padding: const EdgeInsets.fromLTRB(18, 12, 18, 24),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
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
          const SizedBox(height: 16),
          Row(
            children: [
              Container(
                width: 32,
                height: 32,
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(
                    color: palette.primary.withValues(alpha: 0.35),
                  ),
                ),
                child: Icon(
                  Icons.toll_rounded,
                  color: palette.primary,
                  size: 17,
                ),
              ),
              const SizedBox(width: 10),
              const Expanded(
                child: Text(
                  'Select Token',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 16.5,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.2,
                  ),
                ),
              ),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                decoration: BoxDecoration(
                  color: palette.inputWell,
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(color: palette.border),
                ),
                child: Text(
                  '${coins.length} ASSETS',
                  style: const TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.5,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          Flexible(
            child: ListView.separated(
              shrinkWrap: true,
              itemCount: coins.length,
              separatorBuilder: (_, __) => const SizedBox(height: 8),
              itemBuilder: (ctx, i) {
                final c = coins[i];
                final color = _swapCoinColor(c.symbol);
                return EqxHoverSurface(
                  borderRadius: BorderRadius.circular(14),
                  onTap: () => Navigator.pop(ctx, c),
                  builder: (context, hovered) => Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      color: hovered ? palette.raisedSurface : palette.inputWell,
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(
                        color: hovered
                            ? color.withValues(alpha: 0.45)
                            : palette.border,
                      ),
                    ),
                    child: Row(
                      children: [
                        Container(
                          width: 36,
                          height: 36,
                          decoration: BoxDecoration(
                            color: color.withValues(alpha: 0.14),
                            shape: BoxShape.circle,
                            border: Border.all(
                              color: color.withValues(alpha: 0.42),
                            ),
                          ),
                          child: Center(
                            child: Text(
                              c.symbol.length > 4
                                  ? c.symbol.substring(0, 4)
                                  : c.symbol,
                              style: TextStyle(
                                color: color,
                                fontSize: 10,
                                fontWeight: FontWeight.w800,
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                c.symbol,
                                style: const TextStyle(
                                  color: Colors.white,
                                  fontWeight: FontWeight.w700,
                                  fontSize: 14,
                                ),
                              ),
                              Text(
                                c.name,
                                style: const TextStyle(
                                  color: ThemePalette.disabledText,
                                  fontSize: 12,
                                ),
                              ),
                            ],
                          ),
                        ),
                        Icon(
                          Icons.chevron_right_rounded,
                          color: hovered ? color : ThemePalette.disabledText,
                          size: 18,
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
