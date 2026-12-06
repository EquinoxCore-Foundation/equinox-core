import 'dart:async';
import 'dart:math';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';

import '../services/market_feed_service.dart';
import '../services/network_controller.dart';

class CandlePoint {
  final double open;
  final double high;
  final double low;
  final double close;
  final double volume;
  final int timeMs;

  const CandlePoint({
    required this.open,
    required this.high,
    required this.low,
    required this.close,
    required this.volume,
    required this.timeMs,
  });
}

class ProCandlestickChart extends StatefulWidget {
  const ProCandlestickChart({
    super.key,
    required this.symbol,
    this.initialInterval = '15m',
    this.isFullscreen = false,
  });

  final String symbol;
  final String initialInterval;
  final bool isFullscreen;

  @override
  State<ProCandlestickChart> createState() => _ProCandlestickChartState();
}

class _ProCandlestickChartState extends State<ProCandlestickChart>
    with SingleTickerProviderStateMixin {
  static const _timeframes = ['1m', '5m', '15m', '1H', '4H', '1D'];
  static const _minVisibleCandles = 15;
  static const _maxVisibleCandles = 120;
  static const _axisWidth = 68.0;
  static const _bullColor = Color(0xFF10B981);
  static const _bearColor = Color(0xFFF43F5E);
  static const _ema7Color = Color(0xFFF59E0B);
  static const _ema25Color = Color(0xFF38BDF8);
  static const _bollColor = Color(0xFFA78BFA);

  late String _interval;
  List<CandlePoint> _candles = [];
  int _visibleCount = 60;
  double _panOffset = 0;
  int? _crosshairIndex;
  double? _crosshairPrice;
  int _requestId = 0;
  int _gestureStartVisibleCount = 60;
  late final AnimationController _zoomController;
  double _animatedVisibleCount = 60;
  double _zoomStartVisibleCount = 60;
  bool _isLoading = true;
  bool _offline = false;
  bool _showEma7 = true;
  bool _showEma25 = true;
  bool _showBoll = false;
  Timer? _refreshTimer;

  @override
  void initState() {
    super.initState();
    _interval = _timeframes.contains(widget.initialInterval)
        ? widget.initialInterval
        : '15m';
    _zoomController = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 180),
    )..addListener(() {
        final progress = Curves.easeOutCubic.transform(_zoomController.value);
        setState(() {
          _animatedVisibleCount = _zoomStartVisibleCount +
              (_visibleCount - _zoomStartVisibleCount) * progress;
          _clampPanOffset();
        });
      });
    if (NetworkController.instance.backgroundPollingEnabled) {
      _loadCandles();
      _refreshTimer = Timer.periodic(
        const Duration(seconds: 30),
        (_) => _loadCandles(),
      );
    } else {
      _isLoading = false;
      _offline = true;
    }
  }

  @override
  void didUpdateWidget(covariant ProCandlestickChart oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.symbol != widget.symbol &&
        NetworkController.instance.backgroundPollingEnabled) {
      _loadCandles(clearExisting: true);
    }
  }

  @override
  void dispose() {
    _requestId++;
    _refreshTimer?.cancel();
    _refreshTimer = null;
    _zoomController.dispose();
    super.dispose();
  }

  String get _apiInterval {
    switch (_interval) {
      case '1H':
        return '1h';
      case '4H':
        return '4h';
      case '1D':
        return '1d';
      default:
        return _interval;
    }
  }

  int get _coinbaseGranularity {
    switch (_interval) {
      case '1m':
        return 60;
      case '5m':
        return 300;
      case '15m':
        return 900;
      case '1H':
        return 3600;
      case '4H':
        return 21600;
      case '1D':
        return 86400;
      default:
        return 900;
    }
  }

  Future<void> _loadCandles({bool clearExisting = false}) async {
    final requestId = ++_requestId;
    final requestSymbol = widget.symbol.toUpperCase();
    final requestInterval = _apiInterval;
    if (mounted) {
      setState(() {
        if (clearExisting) {
          _candles = [];
          _crosshairIndex = null;
          _crosshairPrice = null;
        }
        _isLoading = _candles.isEmpty;
      });
    }

    try {
      List<CandlePoint> candles = const [];

      // 1. Try Binance public data mirrors first
      final binanceRows = await MarketFeedService.getBinanceJson(
        '/api/v3/klines',
        {
          'symbol': '${requestSymbol}USDT',
          'interval': requestInterval,
          'limit': '120',
        },
      );
      if (binanceRows is List<dynamic> && binanceRows.isNotEmpty) {
        candles = binanceRows.map(_parseCandle).toList(growable: false);
      }

      // 2. Automatic fallback to Coinbase Exchange public candles
      if (candles.isEmpty) {
        final cbRows = await MarketFeedService.getCoinbaseJson(
          '/products/$requestSymbol-USD/candles',
          {'granularity': '$_coinbaseGranularity'},
        );
        if (cbRows is List<dynamic> && cbRows.isNotEmpty) {
          final parsed = <CandlePoint>[];
          for (final row in cbRows.take(120).toList().reversed) {
            if (row is List<dynamic> && row.length >= 6) {
              parsed.add(
                CandlePoint(
                  timeMs: (row[0] as num).toInt() * 1000,
                  low: (row[1] as num).toDouble(),
                  high: (row[2] as num).toDouble(),
                  open: (row[3] as num).toDouble(),
                  close: (row[4] as num).toDouble(),
                  volume: (row[5] as num).toDouble(),
                ),
              );
            }
          }
          candles = parsed;
        }
      }

      if (candles.isEmpty) {
        throw const FormatException('No candle data from exchanges.');
      }

      if (requestId != _requestId || !mounted) return;
      setState(() {
        _candles = candles;
        _offline = false;
        _isLoading = false;
        _panOffset = 0;
        _crosshairIndex = candles.length - 1;
        _crosshairPrice = candles.last.close;
      });
    } catch (_) {
      if (requestId != _requestId || !mounted) return;
      setState(() {
        _candles = [];
        _offline = true;
        _isLoading = false;
        _panOffset = 0;
        _crosshairIndex = null;
        _crosshairPrice = null;
      });
    }
  }

  CandlePoint _parseCandle(dynamic row) {
    if (row is! List<dynamic> || row.length < 6) {
      throw const FormatException('Invalid Binance kline row.');
    }
    return CandlePoint(
      timeMs: (row[0] as num).toInt(),
      open: double.parse(row[1].toString()),
      high: double.parse(row[2].toString()),
      low: double.parse(row[3].toString()),
      close: double.parse(row[4].toString()),
      volume: double.parse(row[5].toString()),
    );
  }

  (int start, int end) get _visibleRange {
    if (_candles.isEmpty) return (0, 0);
    final maxOffset = max(0, _candles.length - _minVisibleCandles);
    final offset = _panOffset.round().clamp(0, maxOffset).toInt();
    final end = _candles.length - offset;
    final visibleCount = _animatedVisibleCount.round();
    final start = max(0, end - visibleCount).toInt();
    return (start, end);
  }

  List<CandlePoint> get _visibleCandles {
    if (_candles.isEmpty) return const [];
    final (start, end) = _visibleRange;
    return _candles.sublist(start, end);
  }

  List<double> _computeEma(int period) {
    if (_candles.isEmpty) return const [];
    final k = 2.0 / (period + 1);
    final out = List<double>.filled(_candles.length, 0);
    var prev = _candles.first.close;
    out[0] = prev;
    for (var i = 1; i < _candles.length; i++) {
      prev = _candles[i].close * k + prev * (1.0 - k);
      out[i] = prev;
    }
    return out;
  }

  (List<double> upper, List<double> lower) _computeBollinger({
    int period = 20,
    double mult = 2.0,
  }) {
    if (_candles.isEmpty) return (const [], const []);
    final upper = List<double>.filled(_candles.length, 0);
    final lower = List<double>.filled(_candles.length, 0);
    for (var i = 0; i < _candles.length; i++) {
      final winStart = max(0, i - period + 1);
      final count = i - winStart + 1;
      var sum = 0.0;
      for (var j = winStart; j <= i; j++) {
        sum += _candles[j].close;
      }
      final mean = sum / count;
      var sqSum = 0.0;
      for (var j = winStart; j <= i; j++) {
        final d = _candles[j].close - mean;
        sqSum += d * d;
      }
      final std = sqrt(sqSum / count);
      upper[i] = mean + mult * std;
      lower[i] = mean - mult * std;
    }
    return (upper, lower);
  }

  void _selectInterval(String interval) {
    if (interval == _interval) return;
    setState(() {
      _interval = interval;
      _panOffset = 0;
    });
    _loadCandles(clearExisting: true);
  }

  void _zoom(int amount) {
    final nextCount =
        (_visibleCount + amount).clamp(_minVisibleCandles, _maxVisibleCandles);
    if (nextCount == _visibleCount) return;
    setState(() {
      _zoomStartVisibleCount = _animatedVisibleCount;
      _visibleCount = nextCount.toInt();
      _clampPanOffset();
    });
    _zoomController.forward(from: 0);
  }

  void _clampPanOffset() {
    _panOffset = _panOffset
        .clamp(0, max(0, _candles.length - _minVisibleCandles))
        .toDouble();
  }

  void _handleScaleStart(ScaleStartDetails details) {
    _gestureStartVisibleCount = _visibleCount;
  }

  void _handleScaleUpdate(ScaleUpdateDetails details, Size size) {
    if (details.pointerCount > 1) {
      final count = (_gestureStartVisibleCount / details.scale)
          .round()
          .clamp(_minVisibleCandles, _maxVisibleCandles)
          .toInt();
      if (count != _visibleCount) {
        _zoomController.stop();
        setState(() {
          _visibleCount = count;
          _animatedVisibleCount = count.toDouble();
          _clampPanOffset();
        });
      }
      return;
    }

    final plotWidth = max(1.0, size.width - _axisWidth);
    final candleStep = plotWidth / _visibleCount;
    final pan = _panOffset + details.focalPointDelta.dx / candleStep;
    final clampedPan =
        pan.clamp(0, max(0, _candles.length - _minVisibleCandles)).toDouble();
    if ((clampedPan - _panOffset).abs() >= 0.1) {
      setState(() => _panOffset = clampedPan);
    }
  }

  void _updateCrosshair(Offset position, Size size) {
    final candles = _visibleCandles;
    if (candles.isEmpty) return;
    final plotWidth = max(1.0, size.width - _axisWidth);
    final index = (position.dx / plotWidth * candles.length)
        .floor()
        .clamp(0, candles.length - 1)
        .toInt();
    final minPrice = candles.map((candle) => candle.low).reduce(min);
    final maxPrice = candles.map((candle) => candle.high).reduce(max);
    final priceRange = max(maxPrice - minPrice, maxPrice.abs() * 0.000001);
    final priceHeight = max(1.0, size.height * 0.80);
    final pricePadding = priceRange * 0.05;
    final chartMin = minPrice - pricePadding;
    final chartMax = maxPrice + pricePadding;
    final chartRange = max(chartMax - chartMin, 0.000001);
    final normalizedY = (position.dy.clamp(4, priceHeight - 4).toDouble() - 4) /
        max(1.0, priceHeight - 8);
    final price = chartMax - normalizedY * chartRange;
    setState(() {
      _crosshairIndex = index;
      _crosshairPrice = price;
    });
  }

  void _showFullscreen() {
    showDialog<void>(
      context: context,
      useSafeArea: false,
      builder: (_) => Dialog.fullscreen(
        backgroundColor: const Color(0xFF09090B),
        child: ProCandlestickChart(
          symbol: widget.symbol,
          initialInterval: _interval,
          isFullscreen: true,
        ),
      ),
    );
  }

  String _formatPrice(double value) => value.toStringAsFixed(value >= 100
      ? 2
      : value >= 1
          ? 3
          : 5);

  @override
  Widget build(BuildContext context) {
    final (start, end) = _visibleRange;
    final candles = _candles.isEmpty ? const <CandlePoint>[] : _candles.sublist(start, end);
    final fullEma7 = _showEma7 && _candles.isNotEmpty ? _computeEma(7) : const <double>[];
    final fullEma25 = _showEma25 && _candles.isNotEmpty ? _computeEma(25) : const <double>[];
    final (fullBollUpper, fullBollLower) = _showBoll && _candles.isNotEmpty
        ? _computeBollinger()
        : (const <double>[], const <double>[]);

    final ema7 = fullEma7.isEmpty ? const <double>[] : fullEma7.sublist(start, end);
    final ema25 = fullEma25.isEmpty ? const <double>[] : fullEma25.sublist(start, end);
    final bollUpper =
        fullBollUpper.isEmpty ? const <double>[] : fullBollUpper.sublist(start, end);
    final bollLower =
        fullBollLower.isEmpty ? const <double>[] : fullBollLower.sublist(start, end);

    final selectedIndex = (_crosshairIndex ?? (candles.length - 1))
        .clamp(0, max(0, candles.length - 1))
        .toInt();
    final selectedCandle = candles.isEmpty ? null : candles[selectedIndex];

    return Container(
      color: const Color(0xFF09090B),
      padding: EdgeInsets.fromLTRB(
        widget.isFullscreen ? 16 : 10,
        widget.isFullscreen ? 12 : 8,
        widget.isFullscreen ? 16 : 10,
        widget.isFullscreen ? 14 : 6,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Container(
                width: 7,
                height: 7,
                decoration: BoxDecoration(
                  color: _offline ? _bearColor : _bullColor,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: 7),
              Expanded(
                child: Text(
                  '${widget.symbol.toUpperCase()}/USDT',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.2,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                decoration: BoxDecoration(
                  color: _offline
                      ? _bearColor.withValues(alpha: 0.12)
                      : _bullColor.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: (_offline ? _bearColor : _bullColor)
                        .withValues(alpha: 0.35),
                  ),
                ),
                child: Text(
                  _isLoading && _candles.isEmpty
                      ? 'LOADING'
                      : _offline
                          ? 'OFFLINE · NO DATA'
                          : 'LIVE KLINE',
                  style: TextStyle(
                    color: _offline ? _bearColor : _bullColor,
                    fontSize: 9,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.4,
                  ),
                ),
              ),
              if (widget.isFullscreen)
                IconButton(
                  tooltip: 'Exit fullscreen',
                  visualDensity: VisualDensity.compact,
                  onPressed: () => Navigator.of(context).maybePop(),
                  icon: const Icon(
                    Icons.fullscreen_exit,
                    color: Colors.white70,
                    size: 19,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 6),
          SizedBox(
            height: 28,
            child: Row(
              children: [
                Expanded(
                  child: SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: [
                        ..._timeframes.map((timeframe) {
                          final active = _interval == timeframe;
                          return Padding(
                            padding: const EdgeInsets.only(right: 3),
                            child: InkWell(
                              onTap: () => _selectInterval(timeframe),
                              borderRadius: BorderRadius.circular(6),
                              child: Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 7,
                                  vertical: 4,
                                ),
                                decoration: BoxDecoration(
                                  color: active
                                      ? const Color(0xFF181B22)
                                      : Colors.transparent,
                                  borderRadius: BorderRadius.circular(6),
                                  border: Border.all(
                                    color: active
                                        ? _bullColor.withValues(alpha: 0.5)
                                        : Colors.transparent,
                                  ),
                                ),
                                child: Text(
                                  timeframe,
                                  style: TextStyle(
                                    color: active
                                        ? _bullColor
                                        : const Color(0xFF71717A),
                                    fontSize: 10,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ),
                          );
                        }),
                        Container(
                          width: 1,
                          height: 14,
                          margin: const EdgeInsets.symmetric(horizontal: 6),
                          color: const Color(0xFF27272A),
                        ),
                        _indicatorPill(
                          label: 'EMA7',
                          active: _showEma7,
                          color: _ema7Color,
                          onTap: () => setState(() => _showEma7 = !_showEma7),
                        ),
                        const SizedBox(width: 4),
                        _indicatorPill(
                          label: 'EMA25',
                          active: _showEma25,
                          color: _ema25Color,
                          onTap: () => setState(() => _showEma25 = !_showEma25),
                        ),
                        const SizedBox(width: 4),
                        _indicatorPill(
                          label: 'BOLL',
                          active: _showBoll,
                          color: _bollColor,
                          onTap: () => setState(() => _showBoll = !_showBoll),
                        ),
                      ],
                    ),
                  ),
                ),
                _controlButton(
                  tooltip: 'Zoom out',
                  icon: Icons.remove,
                  onPressed: () => _zoom(15),
                ),
                _controlButton(
                  tooltip: 'Zoom in',
                  icon: Icons.add,
                  onPressed: () => _zoom(-15),
                ),
                if (!widget.isFullscreen)
                  _controlButton(
                    tooltip: 'Fullscreen',
                    icon: Icons.fullscreen,
                    onPressed: _showFullscreen,
                  ),
              ],
            ),
          ),
          const SizedBox(height: 5),
          SizedBox(
            height: 22,
            child: selectedCandle == null
                ? Align(
                    alignment: Alignment.centerLeft,
                    child: Text(
                      _isLoading
                          ? 'Loading OHLCV…'
                          : 'No live candle data available',
                      style: const TextStyle(
                        color: Color(0xFF71717A),
                        fontSize: 10,
                      ),
                    ),
                  )
                : SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: [
                        _hudValue('O', selectedCandle.open),
                        _hudValue('H', selectedCandle.high),
                        _hudValue('L', selectedCandle.low),
                        _hudValue(
                          'C',
                          selectedCandle.close,
                          color: selectedCandle.close >= selectedCandle.open
                              ? _bullColor
                              : _bearColor,
                        ),
                        _hudVolume(selectedCandle.volume),
                        if (_showEma7 && selectedIndex < ema7.length)
                          _hudValue('EMA7', ema7[selectedIndex],
                              color: _ema7Color),
                        if (_showEma25 && selectedIndex < ema25.length)
                          _hudValue('EMA25', ema25[selectedIndex],
                              color: _ema25Color),
                      ],
                    ),
                  ),
          ),
          const SizedBox(height: 4),
          Expanded(
            child: Container(
              decoration: BoxDecoration(
                color: const Color(0xFF0B0C10),
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: const Color(0xFF1F2229)),
              ),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(8),
                child: _candles.isEmpty
                    ? Center(
                        child: _isLoading
                            ? const CircularProgressIndicator(
                                color: _bullColor,
                                strokeWidth: 2,
                              )
                            : Column(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  const Text(
                                    'No live chart data available.\nCheck your connection and retry.',
                                    textAlign: TextAlign.center,
                                    style: TextStyle(
                                      color: Color(0xFF71717A),
                                      fontSize: 12,
                                    ),
                                  ),
                                  const SizedBox(height: 10),
                                  OutlinedButton.icon(
                                    onPressed: () =>
                                        _loadCandles(clearExisting: true),
                                    icon: const Icon(Icons.refresh_rounded,
                                        size: 14),
                                    label: const Text('Retry Feed',
                                        style: TextStyle(fontSize: 11)),
                                  ),
                                ],
                              ),
                      )
                    : LayoutBuilder(
                        builder: (context, constraints) {
                          final chartSize = Size(
                            constraints.maxWidth,
                            constraints.maxHeight,
                          );
                          return Listener(
                            onPointerSignal: (event) {
                              if (event is PointerScrollEvent) {
                                GestureBinding.instance.pointerSignalResolver
                                    .register(event, (resolvedEvent) {
                                  if (resolvedEvent is PointerScrollEvent) {
                                    _zoom(
                                      resolvedEvent.scrollDelta.dy < 0 ? -5 : 5,
                                    );
                                  }
                                });
                              }
                            },
                            child: MouseRegion(
                              onHover: (event) => _updateCrosshair(
                                  event.localPosition, chartSize),
                              child: GestureDetector(
                                behavior: HitTestBehavior.opaque,
                                onScaleStart: _handleScaleStart,
                                onScaleUpdate: (details) =>
                                    _handleScaleUpdate(details, chartSize),
                                onTapUp: (details) => _updateCrosshair(
                                  details.localPosition,
                                  chartSize,
                                ),
                                child: CustomPaint(
                                  size: chartSize,
                                  painter: _ProCandlestickPainter(
                                    candles: candles,
                                    ema7: ema7,
                                    ema25: ema25,
                                    bollUpper: bollUpper,
                                    bollLower: bollLower,
                                    crosshairIndex: selectedIndex,
                                    crosshairPrice: _crosshairPrice,
                                    priceFormatter: _formatPrice,
                                  ),
                                ),
                              ),
                            ),
                          );
                        },
                      ),
              ),
            ),
          ),
          if (!widget.isFullscreen)
            const Padding(
              padding: EdgeInsets.only(top: 4),
              child: Text(
                'Scroll / pinch to zoom · Drag to pan · Toggle EMA / BOLL above',
                textAlign: TextAlign.center,
                style: TextStyle(color: Color(0xFF52525B), fontSize: 9),
              ),
            ),
        ],
      ),
    );
  }

  Widget _indicatorPill({
    required String label,
    required bool active,
    required Color color,
    required VoidCallback onTap,
  }) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(5),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
        decoration: BoxDecoration(
          color: active ? color.withValues(alpha: 0.14) : Colors.transparent,
          borderRadius: BorderRadius.circular(5),
          border: Border.all(
            color:
                active ? color.withValues(alpha: 0.5) : const Color(0xFF27272A),
          ),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: active ? color : const Color(0xFF71717A),
            fontSize: 9,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  Widget _controlButton({
    required String tooltip,
    required IconData icon,
    required VoidCallback onPressed,
  }) {
    return IconButton(
      tooltip: tooltip,
      visualDensity: VisualDensity.compact,
      padding: EdgeInsets.zero,
      constraints: const BoxConstraints.tightFor(width: 26, height: 26),
      onPressed: onPressed,
      icon: Icon(icon, color: const Color(0xFFA1A1AA), size: 16),
    );
  }

  Widget _hudValue(String label, double value, {Color? color}) {
    return Padding(
      padding: const EdgeInsets.only(right: 10),
      child: RichText(
        text: TextSpan(
          children: [
            TextSpan(
              text: '$label ',
              style: const TextStyle(color: Color(0xFF71717A), fontSize: 9),
            ),
            TextSpan(
              text: _formatPrice(value),
              style: TextStyle(
                color: color ?? const Color(0xFFD4D4D8),
                fontSize: 10,
                fontWeight: FontWeight.w600,
                fontFamily: 'monospace',
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _hudVolume(double value) {
    return Padding(
      padding: const EdgeInsets.only(right: 10),
      child: RichText(
        text: TextSpan(
          children: [
            const TextSpan(
              text: 'V ',
              style: TextStyle(color: Color(0xFF71717A), fontSize: 9),
            ),
            TextSpan(
              text: value.toStringAsFixed(2),
              style: const TextStyle(
                color: Color(0xFFA1A1AA),
                fontSize: 10,
                fontWeight: FontWeight.w600,
                fontFamily: 'monospace',
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ProCandlestickPainter extends CustomPainter {
  const _ProCandlestickPainter({
    required this.candles,
    required this.ema7,
    required this.ema25,
    required this.bollUpper,
    required this.bollLower,
    required this.crosshairIndex,
    required this.crosshairPrice,
    required this.priceFormatter,
  });

  final List<CandlePoint> candles;
  final List<double> ema7;
  final List<double> ema25;
  final List<double> bollUpper;
  final List<double> bollLower;
  final int? crosshairIndex;
  final double? crosshairPrice;
  final String Function(double) priceFormatter;

  static const _bullColor = Color(0xFF10B981);
  static const _bearColor = Color(0xFFF43F5E);
  static const _ema7Color = Color(0xFFF59E0B);
  static const _ema25Color = Color(0xFF38BDF8);
  static const _bollColor = Color(0xFFA78BFA);
  static const _axisWidth = 68.0;
  static const _timeAxisHeight = 18.0;

  @override
  void paint(Canvas canvas, Size size) {
    if (candles.isEmpty || size.width <= _axisWidth || size.height <= 24) {
      return;
    }

    final plotWidth = size.width - _axisWidth;
    final volumeHeight = size.height * 0.17;
    final priceHeight = max(1.0, size.height - volumeHeight - _timeAxisHeight);
    final volumeTop = priceHeight + 3;

    var minPrice = candles.map((c) => c.low).reduce(min);
    var maxPrice = candles.map((c) => c.high).reduce(max);
    if (bollLower.length == candles.length && bollUpper.length == candles.length) {
      minPrice = min(minPrice, bollLower.reduce(min));
      maxPrice = max(maxPrice, bollUpper.reduce(max));
    }

    final range = max(maxPrice - minPrice, maxPrice.abs() * 0.000001);
    final maxVolume =
        max(1.0, candles.map((candle) => candle.volume).reduce(max));
    final pricePadding = range * 0.05;
    final chartMin = minPrice - pricePadding;
    final chartMax = maxPrice + pricePadding;
    final chartRange = max(chartMax - chartMin, 0.000001);
    final step = plotWidth / candles.length;
    final bodyWidth = (step * 0.64).clamp(1.5, 12.0).toDouble();

    double yForPrice(double price) =>
        ((chartMax - price) / chartRange) * (priceHeight - 10) + 5;

    final gridPaint = Paint()
      ..color = const Color(0xFF181B22)
      ..strokeWidth = 0.7;
    for (var index = 0; index <= 4; index++) {
      final y = priceHeight * index / 4;
      canvas.drawLine(Offset(0, y), Offset(plotWidth, y), gridPaint);
      final price = chartMax - chartRange * index / 4;
      _drawText(
        canvas,
        priceFormatter(price),
        Offset(plotWidth + 5, y - 5),
        const TextStyle(
          color: Color(0xFF71717A),
          fontSize: 9,
          fontFamily: 'monospace',
        ),
        maxWidth: _axisWidth - 6,
      );
    }

    canvas.drawLine(
      Offset(plotWidth, 0),
      Offset(plotWidth, size.height - _timeAxisHeight),
      Paint()
        ..color = const Color(0xFF27272A)
        ..strokeWidth = 0.8,
    );

    canvas.drawLine(
      Offset(0, volumeTop),
      Offset(plotWidth, volumeTop),
      Paint()
        ..color = const Color(0xFF181B22)
        ..strokeWidth = 0.7,
    );

    // Bollinger Bands Cloud + Lines
    if (bollUpper.length == candles.length &&
        bollLower.length == candles.length &&
        candles.length > 1) {
      final cloud = Path();
      for (var i = 0; i < candles.length; i++) {
        final x = i * step + step / 2;
        final y = yForPrice(bollUpper[i]);
        if (i == 0) {
          cloud.moveTo(x, y);
        } else {
          cloud.lineTo(x, y);
        }
      }
      for (var i = candles.length - 1; i >= 0; i--) {
        final x = i * step + step / 2;
        cloud.lineTo(x, yForPrice(bollLower[i]));
      }
      cloud.close();
      canvas.drawPath(
        cloud,
        Paint()..color = _bollColor.withValues(alpha: 0.08),
      );
      _drawSeriesLine(
        canvas,
        bollUpper,
        step,
        yForPrice,
        _bollColor.withValues(alpha: 0.65),
        1.0,
      );
      _drawSeriesLine(
        canvas,
        bollLower,
        step,
        yForPrice,
        _bollColor.withValues(alpha: 0.65),
        1.0,
      );
    }

    // Candlesticks + Volume Bars
    for (var index = 0; index < candles.length; index++) {
      final candle = candles[index];
      final x = index * step + step / 2;
      final color = candle.close >= candle.open ? _bullColor : _bearColor;
      final highY = yForPrice(candle.high);
      final lowY = yForPrice(candle.low);
      final openY = yForPrice(candle.open);
      final closeY = yForPrice(candle.close);

      canvas.drawLine(
        Offset(x, highY),
        Offset(x, lowY),
        Paint()
          ..color = color
          ..strokeWidth = 1.1,
      );
      final bodyTop = min(openY, closeY);
      final bodyBottom = max(openY, closeY);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTRB(
            x - bodyWidth / 2,
            bodyTop,
            x + bodyWidth / 2,
            max(bodyBottom, bodyTop + 1.4),
          ),
          const Radius.circular(1.0),
        ),
        Paint()..color = color,
      );

      final barHeight = (candle.volume / maxVolume) * (volumeHeight - 5);
      canvas.drawRect(
        Rect.fromLTRB(
          x - bodyWidth / 2,
          size.height - _timeAxisHeight - barHeight,
          x + bodyWidth / 2,
          size.height - _timeAxisHeight,
        ),
        Paint()..color = color.withValues(alpha: 0.25),
      );
    }

    // EMA Overlays
    if (ema7.length == candles.length && candles.length > 1) {
      _drawSeriesLine(canvas, ema7, step, yForPrice, _ema7Color, 1.3);
    }
    if (ema25.length == candles.length && candles.length > 1) {
      _drawSeriesLine(canvas, ema25, step, yForPrice, _ema25Color, 1.3);
    }

    // Live Last Price Line + Axis Pill
    final lastCandle = candles.last;
    final lastY = yForPrice(lastCandle.close);
    final lastColor =
        lastCandle.close >= lastCandle.open ? _bullColor : _bearColor;
    _drawDashedLine(
      canvas,
      Offset(0, lastY),
      Offset(plotWidth, lastY),
      Paint()
        ..color = lastColor.withValues(alpha: 0.55)
        ..strokeWidth = 0.9,
    );
    _drawPriceTag(
      canvas,
      plotWidth,
      lastY,
      lastCandle.close,
      bgColor: lastColor,
      fgColor: const Color(0xFF09090B),
    );

    _drawTimeLabels(canvas, plotWidth, priceHeight, step);
    _drawCrosshair(
      canvas,
      plotWidth,
      priceHeight,
      step,
      size.height,
      yForPrice,
    );
  }

  void _drawSeriesLine(
    Canvas canvas,
    List<double> values,
    double step,
    double Function(double) yForPrice,
    Color color,
    double strokeWidth,
  ) {
    final path = Path();
    for (var i = 0; i < values.length; i++) {
      final x = i * step + step / 2;
      final y = yForPrice(values[i]);
      if (i == 0) {
        path.moveTo(x, y);
      } else {
        path.lineTo(x, y);
      }
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = strokeWidth,
    );
  }

  void _drawCrosshair(
    Canvas canvas,
    double plotWidth,
    double priceHeight,
    double step,
    double chartHeight,
    double Function(double) yForPrice,
  ) {
    final index = crosshairIndex;
    if (index == null || index < 0 || index >= candles.length) return;
    final x = index * step + step / 2;
    final price = crosshairPrice ?? candles[index].close;
    final y = yForPrice(price).clamp(0.0, priceHeight).toDouble();
    final paint = Paint()
      ..color = Colors.white38
      ..strokeWidth = 0.8;
    _drawDashedLine(canvas, Offset(x, 0), Offset(x, chartHeight), paint);
    _drawDashedLine(canvas, Offset(0, y), Offset(plotWidth, y), paint);
    final selectedColor =
        candles[index].close >= candles[index].open ? _bullColor : _bearColor;
    canvas.drawCircle(
      Offset(x, yForPrice(candles[index].close)),
      3.2,
      Paint()..color = selectedColor,
    );
    _drawPriceTag(
      canvas,
      plotWidth,
      y,
      price,
      bgColor: const Color(0xFF27272A),
      fgColor: Colors.white,
    );
  }

  void _drawPriceTag(
    Canvas canvas,
    double plotWidth,
    double y,
    double price, {
    required Color bgColor,
    required Color fgColor,
  }) {
    final text = priceFormatter(price);
    final tagRect = Rect.fromLTWH(plotWidth + 2, y - 8, _axisWidth - 4, 16);
    canvas.drawRRect(
      RRect.fromRectAndRadius(tagRect, const Radius.circular(4)),
      Paint()..color = bgColor,
    );
    _drawText(
      canvas,
      text,
      Offset(tagRect.left + 4, tagRect.top + 3),
      TextStyle(
        color: fgColor,
        fontSize: 8.5,
        fontWeight: FontWeight.w700,
        fontFamily: 'monospace',
      ),
      maxWidth: tagRect.width - 8,
    );
  }

  void _drawTimeLabels(
    Canvas canvas,
    double plotWidth,
    double priceHeight,
    double step,
  ) {
    final indexes = <int>{0, candles.length ~/ 2, candles.length - 1};
    for (final index in indexes) {
      final time = DateTime.fromMillisecondsSinceEpoch(candles[index].timeMs);
      final label =
          '${time.month.toString().padLeft(2, '0')}/${time.day.toString().padLeft(2, '0')} '
          '${time.hour.toString().padLeft(2, '0')}:${time.minute.toString().padLeft(2, '0')}';
      final x =
          (index * step - 28).clamp(0.0, max(0.0, plotWidth - 58)).toDouble();
      _drawText(
        canvas,
        label,
        Offset(x, priceHeight + 1),
        const TextStyle(
          color: Color(0xFF71717A),
          fontSize: 8,
          fontFamily: 'monospace',
        ),
        maxWidth: 58,
      );
    }
  }

  void _drawDashedLine(Canvas canvas, Offset start, Offset end, Paint paint) {
    const dashLength = 4.0;
    const gapLength = 3.0;
    final delta = end - start;
    final length = delta.distance;
    if (length <= 0) return;
    final direction = delta / length;
    for (var distance = 0.0;
        distance < length;
        distance += dashLength + gapLength) {
      final segmentEnd = min(distance + dashLength, length);
      canvas.drawLine(
        start + direction * distance,
        start + direction * segmentEnd,
        paint,
      );
    }
  }

  void _drawText(
    Canvas canvas,
    String text,
    Offset offset,
    TextStyle style, {
    required double maxWidth,
  }) {
    final painter = TextPainter(
      text: TextSpan(text: text, style: style),
      textDirection: TextDirection.ltr,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: maxWidth);
    painter.paint(canvas, offset);
  }

  @override
  bool shouldRepaint(covariant _ProCandlestickPainter oldDelegate) =>
      oldDelegate.candles != candles ||
      oldDelegate.ema7 != ema7 ||
      oldDelegate.ema25 != ema25 ||
      oldDelegate.bollUpper != bollUpper ||
      oldDelegate.bollLower != bollLower ||
      oldDelegate.crosshairIndex != crosshairIndex ||
      oldDelegate.crosshairPrice != crosshairPrice;
}