import 'dart:async';
import 'dart:convert';
import 'dart:math';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:http/http.dart' as http;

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
  static const _axisWidth = 66.0;
  static const _bullColor = Color(0xFF10B981);
  static const _bearColor = Color(0xFFEF4444);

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

  Future<void> _loadCandles({bool clearExisting = false}) async {
    final requestId = ++_requestId;
    final requestSymbol = widget.symbol;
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
      final uri = Uri.https(
        'api.binance.com',
        '/api/v3/klines',
        {
          'symbol': '${requestSymbol}USDT',
          'interval': requestInterval,
          'limit': '120',
        },
      );
      final response = await http.get(uri).timeout(const Duration(seconds: 8));
      if (response.statusCode != 200) {
        throw StateError('Binance returned ${response.statusCode}.');
      }

      final rows = response.body.isEmpty ? null : _decodeRows(response.body);
      if (rows == null || rows.isEmpty) {
        throw const FormatException('Binance returned no candle data.');
      }

      final candles = rows.map(_parseCandle).toList(growable: false);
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

  List<dynamic>? _decodeRows(String body) {
    final decoded = jsonDecode(body);
    return decoded is List<dynamic> ? decoded : null;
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

  List<CandlePoint> get _visibleCandles {
    if (_candles.isEmpty) return const [];
    final maxOffset = max(0, _candles.length - _minVisibleCandles);
    final offset = _panOffset.round().clamp(0, maxOffset).toInt();
    final end = _candles.length - offset;
    final visibleCount = _animatedVisibleCount.round();
    final start = max(0, end - visibleCount).toInt();
    return _candles.sublist(start, end);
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
          .clamp(
            _minVisibleCandles,
            _maxVisibleCandles,
          )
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
    final priceHeight = max(1.0, size.height * 0.82);
    final pricePadding = priceRange * 0.04;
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
        backgroundColor: const Color(0xFF070A10),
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
    final candles = _visibleCandles;
    final selectedIndex = (_crosshairIndex ?? (candles.length - 1))
        .clamp(0, max(0, candles.length - 1))
        .toInt();
    final selectedCandle = candles.isEmpty ? null : candles[selectedIndex];

    return Container(
      color: const Color(0xFF070A10),
      padding: EdgeInsets.fromLTRB(
        widget.isFullscreen ? 16 : 12,
        widget.isFullscreen ? 12 : 8,
        widget.isFullscreen ? 16 : 12,
        widget.isFullscreen ? 14 : 8,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  '${widget.symbol.toUpperCase()}/USDT',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 14,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                decoration: BoxDecoration(
                  color: _offline
                      ? const Color(0xFFEF4444).withValues(alpha: 0.12)
                      : _bullColor.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(20),
                ),
                child: Text(
                  _isLoading && _candles.isEmpty
                      ? 'LOADING'
                      : _offline
                          ? 'OFFLINE · NO DATA'
                          : 'BINANCE MARKET DATA',
                  style: TextStyle(
                    color: _offline ? _bearColor : _bullColor,
                    fontSize: 9,
                    fontWeight: FontWeight.w700,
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
                    size: 20,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 4),
          SizedBox(
            height: 32,
            child: Row(
              children: [
                Expanded(
                  child: SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: _timeframes.map((timeframe) {
                        final active = _interval == timeframe;
                        return Padding(
                          padding: const EdgeInsets.only(right: 4),
                          child: InkWell(
                            onTap: () => _selectInterval(timeframe),
                            borderRadius: BorderRadius.circular(6),
                            child: Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 8,
                                vertical: 6,
                              ),
                              decoration: BoxDecoration(
                                color: active
                                    ? _bullColor.withValues(alpha: 0.14)
                                    : Colors.transparent,
                                borderRadius: BorderRadius.circular(6),
                              ),
                              child: Text(
                                timeframe,
                                style: TextStyle(
                                  color: active ? _bullColor : Colors.white54,
                                  fontSize: 10,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                            ),
                          ),
                        );
                      }).toList(),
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
          const SizedBox(height: 6),
          SizedBox(
            height: 35,
            child: selectedCandle == null
                ? Center(
                    child: Text(
                      _isLoading
                          ? 'Loading OHLCV…'
                          : 'No live candle data available',
                      style: const TextStyle(
                        color: Colors.white54,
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
                          isBullish:
                              selectedCandle.close >= selectedCandle.open,
                        ),
                        _hudVolume(selectedCandle.volume),
                      ],
                    ),
                  ),
          ),
          const SizedBox(height: 4),
          Expanded(
            child: _candles.isEmpty
                ? Center(
                    child: _isLoading
                        ? const CircularProgressIndicator(
                            color: _bullColor,
                            strokeWidth: 2,
                          )
                        : const Text(
                            'No live chart data available.\nCheck your connection and retry.',
                            textAlign: TextAlign.center,
                            style: TextStyle(
                              color: Colors.white54,
                              fontSize: 12,
                            ),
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
                          onHover: (event) =>
                              _updateCrosshair(event.localPosition, chartSize),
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
          if (!widget.isFullscreen)
            const Padding(
              padding: EdgeInsets.only(top: 5),
              child: Text(
                'Scroll / pinch to zoom · Drag to pan',
                textAlign: TextAlign.center,
                style: TextStyle(color: Colors.white38, fontSize: 9),
              ),
            ),
        ],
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
      constraints: const BoxConstraints.tightFor(width: 30, height: 30),
      onPressed: onPressed,
      icon: Icon(icon, color: Colors.white70, size: 18),
    );
  }

  Widget _hudValue(String label, double value, {bool? isBullish}) {
    return Padding(
      padding: const EdgeInsets.only(right: 10),
      child: RichText(
        text: TextSpan(
          children: [
            TextSpan(
              text: '$label ',
              style: const TextStyle(color: Colors.white38, fontSize: 9),
            ),
            TextSpan(
              text: _formatPrice(value),
              style: TextStyle(
                color: isBullish != null
                    ? (isBullish ? _bullColor : _bearColor)
                    : Colors.white70,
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

  Widget _hudVolume(double value) {
    return RichText(
      text: TextSpan(
        children: [
          const TextSpan(
            text: 'V ',
            style: TextStyle(color: Colors.white38, fontSize: 9),
          ),
          TextSpan(
            text: value.toStringAsFixed(2),
            style: const TextStyle(
              color: Colors.white70,
              fontSize: 10,
              fontWeight: FontWeight.w600,
              fontFamily: 'monospace',
            ),
          ),
        ],
      ),
    );
  }
}

class _ProCandlestickPainter extends CustomPainter {
  const _ProCandlestickPainter({
    required this.candles,
    required this.crosshairIndex,
    required this.crosshairPrice,
    required this.priceFormatter,
  });

  final List<CandlePoint> candles;
  final int? crosshairIndex;
  final double? crosshairPrice;
  final String Function(double) priceFormatter;

  static const _bullColor = Color(0xFF10B981);
  static const _bearColor = Color(0xFFEF4444);
  static const _axisWidth = 66.0;
  static const _timeAxisHeight = 18.0;

  @override
  void paint(Canvas canvas, Size size) {
    if (candles.isEmpty || size.width <= _axisWidth || size.height <= 20) {
      return;
    }

    final plotWidth = size.width - _axisWidth;
    final volumeHeight = size.height * 0.18;
    final priceHeight = max(1.0, size.height - volumeHeight - _timeAxisHeight);
    final volumeTop = priceHeight + 3;
    final minPrice = candles.map((candle) => candle.low).reduce(min);
    final maxPrice = candles.map((candle) => candle.high).reduce(max);
    final range = max(maxPrice - minPrice, maxPrice.abs() * 0.000001);
    final maxVolume =
        max(1.0, candles.map((candle) => candle.volume).reduce(max));
    final pricePadding = range * 0.04;
    final chartMin = minPrice - pricePadding;
    final chartMax = maxPrice + pricePadding;
    final chartRange = max(chartMax - chartMin, 0.000001);
    final step = plotWidth / candles.length;
    final bodyWidth = (step * 0.64).clamp(1.4, 12.0).toDouble();

    double yForPrice(double price) =>
        ((chartMax - price) / chartRange) * (priceHeight - 8) + 4;

    final gridPaint = Paint()
      ..color = const Color(0xFF1A2232)
      ..strokeWidth = 0.7;
    for (var index = 0; index <= 4; index++) {
      final y = priceHeight * index / 4;
      canvas.drawLine(Offset(0, y), Offset(plotWidth, y), gridPaint);
      final price = chartMax - chartRange * index / 4;
      _drawText(
        canvas,
        priceFormatter(price),
        Offset(plotWidth + 5, y - 5),
        const TextStyle(color: Colors.white38, fontSize: 9),
        maxWidth: _axisWidth - 5,
      );
    }

    final volumeGrid = Paint()
      ..color = Colors.white.withValues(alpha: 0.045)
      ..strokeWidth = 0.6;
    canvas.drawLine(
      Offset(0, volumeTop),
      Offset(plotWidth, volumeTop),
      volumeGrid,
    );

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
      canvas.drawRect(
        Rect.fromLTRB(
          x - bodyWidth / 2,
          bodyTop,
          x + bodyWidth / 2,
          max(bodyBottom, bodyTop + 1.3),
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
        Paint()..color = color.withValues(alpha: 0.28),
      );
    }

    final lastCandle = candles.last;
    final lastY = yForPrice(lastCandle.close);
    final lastColor =
        lastCandle.close >= lastCandle.open ? _bullColor : _bearColor;
    _drawDashedLine(
      canvas,
      Offset(0, lastY),
      Offset(plotWidth, lastY),
      Paint()
        ..color = lastColor.withValues(alpha: 0.45)
        ..strokeWidth = 0.8,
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
      ..color = Colors.white54
      ..strokeWidth = 0.8;
    _drawDashedLine(canvas, Offset(x, 0), Offset(x, chartHeight), paint);
    _drawDashedLine(canvas, Offset(0, y), Offset(plotWidth, y), paint);
    final selectedColor =
        candles[index].close >= candles[index].open ? _bullColor : _bearColor;
    canvas.drawCircle(
      Offset(x, yForPrice(candles[index].close)),
      3,
      Paint()..color = selectedColor,
    );
    _drawPriceTag(canvas, plotWidth, y, price);
  }

  void _drawPriceTag(Canvas canvas, double plotWidth, double y, double price) {
    final text = priceFormatter(price);
    final tagRect = Rect.fromLTWH(plotWidth + 2, y - 8, _axisWidth - 4, 16);
    canvas.drawRRect(
      RRect.fromRectAndRadius(tagRect, const Radius.circular(3)),
      Paint()..color = const Color(0xFF374151),
    );
    _drawText(
      canvas,
      text,
      Offset(tagRect.left + 3, tagRect.top + 3),
      const TextStyle(
        color: Colors.white,
        fontSize: 8,
        fontWeight: FontWeight.w600,
      ),
      maxWidth: tagRect.width - 6,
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
        const TextStyle(color: Colors.white38, fontSize: 8),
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
      oldDelegate.crosshairIndex != crosshairIndex ||
      oldDelegate.crosshairPrice != crosshairPrice;
}
