import 'dart:async';
import 'dart:convert';
import 'dart:math';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'services/market_feed_service.dart';
import 'services/network_controller.dart';
import 'widgets/pro_candlestick_chart.dart';

class LiveTicker {
  final String symbol;
  final String pair;
  final double price;
  final double changePct;
  final double high24h;
  final double low24h;
  final double quoteVol;

  const LiveTicker({
    required this.symbol,
    required this.pair,
    required this.price,
    required this.changePct,
    required this.high24h,
    required this.low24h,
    required this.quoteVol,
  });
}

class MarketTrade {
  final String time;
  final bool isBuy;
  final double price;
  final double qty;
  final double valueUsd;

  const MarketTrade({
    required this.time,
    required this.isBuy,
    required this.price,
    required this.qty,
    required this.valueUsd,
  });
}

class OrderBookLevel {
  final double price;
  final double qty;

  const OrderBookLevel({required this.price, required this.qty});
}

class PerpPosition {
  final String id;
  final String symbol;
  final bool isLong;
  final double marginUsd;
  final int leverage;
  final double entryPrice;
  final double liqPrice;

  const PerpPosition({
    required this.id,
    required this.symbol,
    required this.isLong,
    required this.marginUsd,
    required this.leverage,
    required this.entryPrice,
    required this.liqPrice,
  });

  double get sizeUsd => marginUsd * leverage;
}

class TrackedWallet {
  final String label;
  final String address;

  const TrackedWallet({required this.label, required this.address});
}

class EqxLiveMarketTab extends StatefulWidget {
  const EqxLiveMarketTab({super.key});

  @override
  State<EqxLiveMarketTab> createState() => _EqxLiveMarketTabState();
}

class _EqxLiveMarketTabState extends State<EqxLiveMarketTab> {
  static const _bgCanvas = Color(0xFF09090B);
  static const _bgPanel = Color(0xFF0F1117);
  static const _bgRaised = Color(0xFF161922);
  static const _borderCol = Color(0xFF232630);
  static const _bull = Color(0xFF10B981);
  static const _bear = Color(0xFFF43F5E);
  static const _gold = Color(0xFFF59E0B);

  static const List<String> _symbols = [
    'BTCUSDT',
    'ETHUSDT',
    'SOLUSDT',
    'BNBUSDT',
    'XRPUSDT',
    'DOGEUSDT',
    'AVAXUSDT',
    'LINKUSDT',
  ];
  String _selectedSymbol = 'BTCUSDT';
  int _leftTab = 1; // 0: Tokens, 1: Perps, 2: Track
  int _bottomTab = 0; // 0: Order Book, 1: Live Trades, 2: Positions, 3: My Trades

  List<LiveTicker> _tickers = [];
  List<MarketTrade> _recentTrades = [];
  List<OrderBookLevel> _asks = [];
  List<OrderBookLevel> _bids = [];

  final List<MarketTrade> _myTrades = [];
  final List<PerpPosition> _perpPositions = [];
  final List<TrackedWallet> _trackedWallets = [
    const TrackedWallet(
      label: 'Base Whale #1',
      address: '0x71C7656EC7ab88b098defB751B7401B5f6d8976F',
    ),
  ];

  bool _loading = true;
  bool _showWatchlist = true;
  bool _showBook = true;
  bool _showOrderPanel = true;
  bool _isPerpsMode = true;
  bool _isLongOrBuy = true;
  int _leverage = 20;
  double _paperUsdt = 10000.0;
  String _feedStatus = 'Connecting...';
  Timer? _timer;

  final TextEditingController _amountCtrl = TextEditingController(text: '250');
  final TextEditingController _searchCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    if (NetworkController.instance.backgroundPollingEnabled) {
      _refreshAll();
      _timer = Timer.periodic(const Duration(seconds: 5), (_) => _refreshAll());
    } else {
      _loading = false;
      _feedStatus = 'Offline';
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    _amountCtrl.dispose();
    _searchCtrl.dispose();
    super.dispose();
  }

  String get _baseCoin => _selectedSymbol.replaceAll('USDT', '');

  LiveTicker? get _activeTicker {
    for (final t in _tickers) {
      if (t.pair == _selectedSymbol) return t;
    }
    return null;
  }

  Future<void> _refreshAll() async {
    await Future.wait([
      _fetchTickers(),
      _fetchRecentTrades(),
      _fetchOrderBook(),
    ]);
  }

  Future<void> _fetchTickers() async {
    try {
      final data = await MarketFeedService.getBinanceJson(
        '/api/v3/ticker/24hr',
        {'symbols': jsonEncode(_symbols)},
      );
      if (data is List<dynamic> && data.isNotEmpty) {
        final parsed = data.map((item) {
          final m = item as Map<String, dynamic>;
          final pair = m['symbol'].toString();
          return LiveTicker(
            symbol: pair.replaceAll('USDT', ''),
            pair: pair,
            price: double.tryParse(m['lastPrice'].toString()) ?? 0,
            changePct: double.tryParse(m['priceChangePercent'].toString()) ?? 0,
            high24h: double.tryParse(m['highPrice'].toString()) ?? 0,
            low24h: double.tryParse(m['lowPrice'].toString()) ?? 0,
            quoteVol: double.tryParse(m['quoteVolume'].toString()) ?? 0,
          );
        }).toList();
        if (mounted) {
          setState(() {
            _tickers = parsed;
            _feedStatus = 'Live Feed';
            _loading = false;
          });
        }
        return;
      }

      // Fallback to Coinbase Exchange stats
      final fallback = await Future.wait(
        _symbols.map((pair) async {
          final sym = pair.replaceAll('USDT', '');
          final stats =
              await MarketFeedService.getCoinbaseJson('/products/$sym-USD/stats');
          if (stats is Map<String, dynamic>) {
            final last = double.tryParse(stats['last'].toString()) ?? 0;
            final open = double.tryParse(stats['open'].toString()) ?? last;
            final high = double.tryParse(stats['high'].toString()) ?? last;
            final low = double.tryParse(stats['low'].toString()) ?? last;
            final vol = double.tryParse(stats['volume'].toString()) ?? 0;
            if (last > 0) {
              final pct = open > 0 ? ((last - open) / open) * 100 : 0.0;
              return LiveTicker(
                symbol: sym,
                pair: pair,
                price: last,
                changePct: pct,
                high24h: high,
                low24h: low,
                quoteVol: vol * last,
              );
            }
          }
          return null;
        }),
      );
      final parsed = fallback.whereType<LiveTicker>().toList();
      if (mounted && parsed.isNotEmpty) {
        setState(() {
          _tickers = parsed;
          _feedStatus = 'Live Feed';
          _loading = false;
        });
        return;
      }
    } catch (_) {}
    if (mounted) setState(() => _loading = false);
  }

  Future<void> _fetchRecentTrades() async {
    try {
      final rows = await MarketFeedService.getBinanceJson(
        '/api/v3/trades',
        {'symbol': _selectedSymbol, 'limit': '20'},
      );
      if (rows is List<dynamic> && rows.isNotEmpty) {
        final list = rows.reversed.map((row) {
          final m = row as Map<String, dynamic>;
          final p = double.tryParse(m['price'].toString()) ?? 0;
          final q = double.tryParse(m['qty'].toString()) ?? 0;
          final dt =
              DateTime.fromMillisecondsSinceEpoch((m['time'] as num).toInt());
          final ts =
              '${dt.hour.toString().padLeft(2, '0')}:${dt.minute.toString().padLeft(2, '0')}:${dt.second.toString().padLeft(2, '0')}';
          return MarketTrade(
            time: ts,
            isBuy: !(m['isBuyerMaker'] == true),
            price: p,
            qty: q,
            valueUsd: p * q,
          );
        }).toList();
        if (mounted) setState(() => _recentTrades = list);
        return;
      }

      final cbRows = await MarketFeedService.getCoinbaseJson(
        '/products/$_baseCoin-USD/trades',
        {'limit': '20'},
      );
      if (cbRows is List<dynamic> && cbRows.isNotEmpty) {
        final list = cbRows.map((row) {
          final m = row as Map<String, dynamic>;
          final p = double.tryParse(m['price'].toString()) ?? 0;
          final q = double.tryParse(m['size'].toString()) ?? 0;
          final dt =
              DateTime.tryParse(m['time'].toString())?.toLocal() ?? DateTime.now();
          final ts =
              '${dt.hour.toString().padLeft(2, '0')}:${dt.minute.toString().padLeft(2, '0')}:${dt.second.toString().padLeft(2, '0')}';
          return MarketTrade(
            time: ts,
            isBuy: m['side'].toString().toLowerCase() == 'buy',
            price: p,
            qty: q,
            valueUsd: p * q,
          );
        }).toList();
        if (mounted) setState(() => _recentTrades = list);
      }
    } catch (_) {}
  }

  Future<void> _fetchOrderBook() async {
    try {
      var data = await MarketFeedService.getBinanceJson(
        '/api/v3/depth',
        {'symbol': _selectedSymbol, 'limit': '10'},
      );
      data ??= await MarketFeedService.getCoinbaseJson(
        '/products/$_baseCoin-USD/book',
        {'level': '2'},
      );
      if (data is Map<String, dynamic> &&
          data['asks'] is List<dynamic> &&
          data['bids'] is List<dynamic>) {
        final rawAsks =
            (data['asks'] as List<dynamic>).take(8).toList().reversed;
        final rawBids = (data['bids'] as List<dynamic>).take(8);
        final asks = rawAsks
            .map((e) => OrderBookLevel(
                  price: double.tryParse(e[0].toString()) ?? 0,
                  qty: double.tryParse(e[1].toString()) ?? 0,
                ))
            .toList();
        final bids = rawBids
            .map((e) => OrderBookLevel(
                  price: double.tryParse(e[0].toString()) ?? 0,
                  qty: double.tryParse(e[1].toString()) ?? 0,
                ))
            .toList();
        if (mounted) {
          setState(() {
            _asks = asks;
            _bids = bids;
          });
        }
      }
    } catch (_) {}
  }

  double _calcLiqPrice(double entry, int lev, bool isLong) {
    if (entry <= 0 || lev <= 0) return 0;
    final factor = 0.9 / lev;
    return isLong ? entry * (1 - factor) : entry * (1 + factor);
  }

  void _applyMarginPercent(double fraction) {
    final val = (_paperUsdt * fraction).clamp(0.0, _paperUsdt);
    setState(() {
      _amountCtrl.text = val.toStringAsFixed(2);
    });
  }

  void _executeOrder() {
    final t = _activeTicker;
    if (t == null || t.price <= 0) return;
    final margin = double.tryParse(_amountCtrl.text.trim()) ?? 0;
    if (margin <= 0) return;

    if (margin > _paperUsdt) {
      _toast('Insufficient demo USDT balance', err: true);
      return;
    }

    final now = DateTime.now();
    final ts =
        '${now.hour.toString().padLeft(2, '0')}:${now.minute.toString().padLeft(2, '0')}:${now.second.toString().padLeft(2, '0')}';
    HapticFeedback.mediumImpact();

    if (_isPerpsMode) {
      final liq = _calcLiqPrice(t.price, _leverage, _isLongOrBuy);
      final pos = PerpPosition(
        id: '${now.millisecondsSinceEpoch}',
        symbol: _baseCoin,
        isLong: _isLongOrBuy,
        marginUsd: margin,
        leverage: _leverage,
        entryPrice: t.price,
        liqPrice: liq,
      );
      setState(() {
        _paperUsdt -= margin;
        _perpPositions.insert(0, pos);
        _myTrades.insert(
          0,
          MarketTrade(
            time: ts,
            isBuy: _isLongOrBuy,
            price: t.price,
            qty: pos.sizeUsd / t.price,
            valueUsd: pos.sizeUsd,
          ),
        );
        _bottomTab = 2;
      });
      _toast(
          'Paper simulation: ${_isLongOrBuy ? "Long" : "Short"} ${_leverage}x $_baseCoin at \$${_fmtPrice(t.price)}. No order was sent.');
    } else {
      final qty = (margin * 0.999) / t.price;
      setState(() {
        _paperUsdt -= margin;
        _myTrades.insert(
            0,
            MarketTrade(
                time: ts,
                isBuy: _isLongOrBuy,
                price: t.price,
                qty: qty,
                valueUsd: margin));
        _bottomTab = 3;
      });
      _toast(
          'Paper simulation: ${_isLongOrBuy ? "Buy" : "Sell"} ${qty.toStringAsFixed(4)} $_baseCoin at \$${_fmtPrice(t.price)}. No order was sent.');
    }
  }

  void _closePerpPosition(PerpPosition pos) {
    final mark =
        _tickers.where((t) => t.symbol == pos.symbol).firstOrNull?.price ??
            pos.entryPrice;
    final priceDiff =
        pos.isLong ? (mark - pos.entryPrice) : (pos.entryPrice - mark);
    final pnl = (priceDiff / pos.entryPrice) * pos.sizeUsd;
    final returned = (pos.marginUsd + pnl).clamp(0.0, double.infinity);

    HapticFeedback.mediumImpact();
    setState(() {
      _perpPositions.removeWhere((p) => p.id == pos.id);
      _paperUsdt += returned;
    });
    _toast(
        'Paper position closed • simulated P&L: ${pnl >= 0 ? '+' : ''}\$${pnl.toStringAsFixed(2)}. No order was sent.');
  }

  void _showAddWalletDialog() {
    final labelCtrl = TextEditingController();
    final addrCtrl = TextEditingController();
    showDialog<void>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: _bgPanel,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(14),
          side: const BorderSide(color: _borderCol),
        ),
        title: const Text('Track Wallet Address',
            style: TextStyle(color: Colors.white, fontSize: 16)),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(
              controller: labelCtrl,
              style: const TextStyle(color: Colors.white, fontSize: 13),
              decoration: const InputDecoration(
                hintText: 'Label (e.g. Smart Money #1)',
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              controller: addrCtrl,
              style: const TextStyle(color: Colors.white, fontSize: 13),
              decoration: const InputDecoration(
                hintText: '0x..., SOL or EQX Address',
              ),
            ),
          ],
        ),
        actions: [
          TextButton(
              onPressed: () => Navigator.pop(ctx), child: const Text('Cancel')),
          FilledButton(
            onPressed: () {
              final a = addrCtrl.text.trim();
              if (a.isNotEmpty) {
                setState(() {
                  _trackedWallets.insert(
                    0,
                    TrackedWallet(
                      label: labelCtrl.text.trim().isEmpty
                          ? 'Tracked Wallet'
                          : labelCtrl.text.trim(),
                      address: a,
                    ),
                  );
                });
              }
              Navigator.pop(ctx);
            },
            child: const Text('Add'),
          ),
        ],
      ),
    );
  }

  void _toast(String msg, {bool err = false}) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(msg),
        backgroundColor: err ? _bear : const Color(0xFF059669),
      ),
    );
  }

  String _fmtPrice(double p) {
    if (p >= 100) return p.toStringAsFixed(2);
    if (p >= 1) return p.toStringAsFixed(3);
    return p.toStringAsFixed(5);
  }

  String _fmtCompact(double v) {
    if (v >= 1e9) return '\$${(v / 1e9).toStringAsFixed(2)}B';
    if (v >= 1e6) return '\$${(v / 1e6).toStringAsFixed(2)}M';
    if (v >= 1e3) return '\$${(v / 1e3).toStringAsFixed(1)}K';
    return '\$${v.toStringAsFixed(2)}';
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = constraints.maxWidth;
        return Container(
          color: _bgCanvas,
          child: Column(
            children: [
              _buildTopStatusStrip(),
              Expanded(
                child: width >= 1140
                    ? _buildPro4ColumnLayout()
                    : width >= 860
                        ? _buildDesktop3ColumnLayout()
                        : _buildMobileLayout(),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildTopStatusStrip() {
    final t = _activeTicker;
    final up = (t?.changePct ?? 0) >= 0;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
      decoration: const BoxDecoration(
        color: _bgPanel,
        border: Border(bottom: BorderSide(color: _borderCol)),
      ),
      child: Row(
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
            decoration: BoxDecoration(
              color: _bull.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(6),
              border: Border.all(color: _bull.withValues(alpha: 0.35)),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 6,
                  height: 6,
                  decoration: const BoxDecoration(
                    color: _bull,
                    shape: BoxShape.circle,
                  ),
                ),
                const SizedBox(width: 5),
                Text(
                  'PAPER DEMO • $_feedStatus',
                  style: const TextStyle(
                    color: _bull,
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          if (t != null)
            Expanded(
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: Row(
                  children: [
                    Text(
                      _isPerpsMode ? '$_baseCoin-PERP' : '$_baseCoin/USDT',
                      style: const TextStyle(
                        color: Colors.white,
                        fontWeight: FontWeight.w800,
                        fontSize: 13,
                      ),
                    ),
                    const SizedBox(width: 14),
                    _statMini(
                      'Mark',
                      '\$${t.price.toStringAsFixed(t.price < 10 ? 4 : 2)}',
                      up ? _bull : _bear,
                    ),
                    _statMini(
                      '24h',
                      '${up ? '+' : ''}${t.changePct.toStringAsFixed(2)}%',
                      up ? _bull : _bear,
                    ),
                    _statMini(
                      '24h High',
                      '\$${t.high24h.toStringAsFixed(t.high24h < 10 ? 4 : 2)}',
                      const Color(0xFFD4D4D8),
                    ),
                    _statMini(
                      '24h Low',
                      '\$${t.low24h.toStringAsFixed(t.low24h < 10 ? 4 : 2)}',
                      const Color(0xFFD4D4D8),
                    ),
                    _statMini(
                      '24h Vol',
                      _fmtCompact(t.quoteVol),
                      const Color(0xFFA1A1AA),
                    ),
                  ],
                ),
              ),
            )
          else
            const Spacer(),
          const SizedBox(width: 6),
          if (MediaQuery.of(context).size.width >= 900) ...[
            _panelToggleChip('Pairs', _showWatchlist,
                () => setState(() => _showWatchlist = !_showWatchlist)),
            const SizedBox(width: 4),
            _panelToggleChip('Book', _showBook,
                () => setState(() => _showBook = !_showBook)),
            const SizedBox(width: 4),
            _panelToggleChip('Trade', _showOrderPanel,
                () => setState(() => _showOrderPanel = !_showOrderPanel)),
            const SizedBox(width: 4),
            _panelToggleChip(
              'Full Chart',
              !_showWatchlist && !_showBook && !_showOrderPanel,
              () => setState(() {
                final focus = _showWatchlist || _showBook || _showOrderPanel;
                _showWatchlist = !focus;
                _showBook = !focus;
                _showOrderPanel = !focus;
              }),
            ),
            const SizedBox(width: 8),
          ],
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
            decoration: BoxDecoration(
              color: _gold.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(6),
              border: Border.all(color: _gold.withValues(alpha: 0.35)),
            ),
            child: const Text(
              'No live trading',
              style: TextStyle(
                color: _gold,
                fontSize: 9.5,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _statMini(String label, String val, Color color) {
    return Padding(
      padding: const EdgeInsets.only(right: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: const TextStyle(color: Color(0xFF71717A), fontSize: 9),
          ),
          Text(
            val,
            style: TextStyle(
              color: color,
              fontSize: 11.5,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
        ],
      ),
    );
  }

  // 4-Zone Institutional Pro Terminal with Collapsible Panels
  Widget _buildPro4ColumnLayout() {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_showWatchlist) SizedBox(width: 222, child: _buildLeftPanel()),
        Expanded(
          child: Column(
            children: [
              Expanded(flex: 66, child: _buildChartPanel()),
              const Divider(height: 1, color: _borderCol),
              Expanded(
                flex: 34,
                child: _buildBottomPanel(hasDedicatedBook: _showBook),
              ),
            ],
          ),
        ),
        if (_showBook)
          SizedBox(width: 222, child: _buildVerticalOrderBookColumn()),
        if (_showOrderPanel)
          SizedBox(width: 284, child: _buildRightExecutionPanel()),
      ],
    );
  }

  // 3-Zone Desktop Layout with Collapsible Panels
  Widget _buildDesktop3ColumnLayout() {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_showWatchlist) SizedBox(width: 215, child: _buildLeftPanel()),
        Expanded(
          child: Column(
            children: [
              Expanded(flex: 62, child: _buildChartPanel()),
              const Divider(height: 1, color: _borderCol),
              Expanded(
                flex: 38,
                child: _buildBottomPanel(hasDedicatedBook: false),
              ),
            ],
          ),
        ),
        if (_showOrderPanel)
          SizedBox(width: 280, child: _buildRightExecutionPanel()),
      ],
    );
  }

  Widget _panelToggleChip(String label, bool active, VoidCallback onTap) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(6),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
        decoration: BoxDecoration(
          color: active ? _bgRaised : Colors.transparent,
          borderRadius: BorderRadius.circular(6),
          border: Border.all(
            color: active ? _bull.withValues(alpha: 0.45) : _borderCol,
          ),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: active ? _bull : const Color(0xFF71717A),
            fontSize: 9.5,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  Widget _buildMobileLayout() {
    return ListView(
      padding: const EdgeInsets.only(bottom: 40),
      children: [
        SizedBox(height: 310, child: _buildChartPanel()),
        const Divider(height: 1, color: _borderCol),
        _buildRightExecutionPanel(scrollable: false),
        const Divider(height: 1, color: _borderCol),
        SizedBox(height: 290, child: _buildBottomPanel(hasDedicatedBook: false)),
        const Divider(height: 1, color: _borderCol),
        SizedBox(height: 260, child: _buildLeftPanel()),
      ],
    );
  }

  Widget _buildLeftPanel() {
    return Container(
      decoration: const BoxDecoration(
        color: _bgPanel,
        border: Border(right: BorderSide(color: _borderCol)),
      ),
      child: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(10, 8, 8, 6),
            child: Row(
              children: [
                Expanded(
                  child: SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Row(
                      children: [
                        _miniTab(
                            'Tokens',
                            _leftTab == 0,
                            () => setState(() {
                                  _leftTab = 0;
                                  _isPerpsMode = false;
                                })),
                        _miniTab(
                            'Perps',
                            _leftTab == 1,
                            () => setState(() {
                                  _leftTab = 1;
                                  _isPerpsMode = true;
                                })),
                        _miniTab('Track', _leftTab == 2,
                            () => setState(() => _leftTab = 2)),
                      ],
                    ),
                  ),
                ),
                if (_leftTab == 2)
                  InkWell(
                    onTap: _showAddWalletDialog,
                    borderRadius: BorderRadius.circular(6),
                    child: const Padding(
                      padding: EdgeInsets.all(4),
                      child: Icon(Icons.add, color: _bull, size: 17),
                    ),
                  ),
              ],
            ),
          ),
          if (_leftTab != 2)
            Padding(
              padding: const EdgeInsets.fromLTRB(10, 0, 10, 8),
              child: SizedBox(
                height: 32,
                child: TextField(
                  controller: _searchCtrl,
                  onChanged: (_) => setState(() {}),
                  style: const TextStyle(color: Colors.white, fontSize: 11.5),
                  decoration: InputDecoration(
                    hintText: 'Search pair…',
                    hintStyle:
                        const TextStyle(color: Color(0xFF71717A), fontSize: 11),
                    prefixIcon: const Icon(Icons.search,
                        color: Color(0xFF71717A), size: 15),
                    filled: true,
                    fillColor: _bgCanvas,
                    isDense: true,
                    contentPadding:
                        const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: _borderCol),
                    ),
                    enabledBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: _borderCol),
                    ),
                    focusedBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: _bull),
                    ),
                  ),
                ),
              ),
            ),
          const Divider(height: 1, color: _borderCol),
          Expanded(
            child: _leftTab == 2
                ? _buildWalletTrackerList()
                : _buildMarketWatchlist(),
          ),
        ],
      ),
    );
  }

  Widget _buildWalletTrackerList() {
    if (_trackedWallets.isEmpty) {
      return Center(
        child: TextButton.icon(
          onPressed: _showAddWalletDialog,
          icon: const Icon(Icons.add, color: _bull),
          label: const Text('Add Wallet to Track',
              style: TextStyle(color: Colors.white70, fontSize: 12)),
        ),
      );
    }
    return ListView.builder(
      itemCount: _trackedWallets.length,
      itemBuilder: (context, i) {
        final w = _trackedWallets[i];
        final short = w.address.length > 14
            ? '${w.address.substring(0, 6)}...${w.address.substring(w.address.length - 5)}'
            : w.address;
        return Material(
          type: MaterialType.transparency,
          child: ListTile(
            dense: true,
            title: Text(w.label,
                style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12,
                    fontWeight: FontWeight.w600)),
            subtitle: Text(short,
                style: const TextStyle(
                    color: Color(0xFF71717A),
                    fontSize: 10,
                    fontFamily: 'monospace')),
            trailing: IconButton(
              icon:
                  const Icon(Icons.close, size: 15, color: Color(0xFF71717A)),
              onPressed: () => setState(() => _trackedWallets.removeAt(i)),
            ),
            onTap: () {
              Clipboard.setData(ClipboardData(text: w.address));
              _toast('Copied ${w.label} address');
            },
          ),
        );
      },
    );
  }

  Widget _buildMarketWatchlist() {
    if (_loading) {
      return const Center(
          child: CircularProgressIndicator(color: _bull, strokeWidth: 2));
    }
    final q = _searchCtrl.text.trim().toLowerCase();
    final filtered = _tickers
        .where((t) =>
            q.isEmpty ||
            t.symbol.toLowerCase().contains(q) ||
            t.pair.toLowerCase().contains(q))
        .toList();

    return ListView.builder(
      itemCount: filtered.length,
      itemBuilder: (context, i) {
        final t = filtered[i];
        final sel = t.pair == _selectedSymbol;
        final up = t.changePct >= 0;
        return InkWell(
          onTap: () {
            setState(() => _selectedSymbol = t.pair);
            _refreshAll();
          },
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            decoration: BoxDecoration(
              color: sel ? _bgRaised : Colors.transparent,
              border: Border(
                left: BorderSide(
                  color: sel ? _bull : Colors.transparent,
                  width: 2.5,
                ),
                bottom: const BorderSide(color: Color(0xFF181B22)),
              ),
            ),
            child: Row(
              children: [
                Container(
                  width: 26,
                  height: 26,
                  decoration: BoxDecoration(
                    color: _bgCanvas,
                    borderRadius: BorderRadius.circular(7),
                    border: Border.all(
                      color: sel ? _bull.withValues(alpha: 0.4) : _borderCol,
                    ),
                  ),
                  alignment: Alignment.center,
                  child: Text(
                    t.symbol.substring(0, min(3, t.symbol.length)),
                    style: const TextStyle(
                      color: _gold,
                      fontSize: 8.5,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Text(
                            t.symbol,
                            style: const TextStyle(
                              color: Colors.white,
                              fontSize: 12,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          if (_leftTab == 1) ...[
                            const SizedBox(width: 4),
                            Container(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 4, vertical: 1),
                              decoration: BoxDecoration(
                                color: _bgCanvas,
                                borderRadius: BorderRadius.circular(4),
                                border: Border.all(color: _borderCol),
                              ),
                              child: const Text(
                                '40x',
                                style: TextStyle(
                                  color: Color(0xFFA1A1AA),
                                  fontSize: 8,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                            ),
                          ],
                        ],
                      ),
                      Text(
                        _fmtCompact(t.quoteVol),
                        style: const TextStyle(
                          color: Color(0xFF71717A),
                          fontSize: 9.5,
                        ),
                      ),
                    ],
                  ),
                ),
                Column(
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    Text(
                      '\$${t.price.toStringAsFixed(t.price < 10 ? 3 : 2)}',
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 11,
                        fontWeight: FontWeight.w600,
                        fontFamily: 'monospace',
                        fontFeatures: [FontFeature.tabularFigures()],
                      ),
                    ),
                    const SizedBox(height: 2),
                    Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 5, vertical: 1),
                      decoration: BoxDecoration(
                        color: (up ? _bull : _bear).withValues(alpha: 0.14),
                        borderRadius: BorderRadius.circular(4),
                      ),
                      child: Text(
                        '${up ? '+' : ''}${t.changePct.toStringAsFixed(2)}%',
                        style: TextStyle(
                          color: up ? _bull : _bear,
                          fontSize: 9.5,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildChartPanel() {
    return ProCandlestickChart(
      symbol: _baseCoin,
      key: const ValueKey('markets-pro-candlestick-chart'),
    );
  }

  // Dedicated Pro Vertical Order Book Column (Asks Top -> Spread Mid -> Bids Bottom)
  Widget _buildVerticalOrderBookColumn() {
    final maxQty =
        [..._asks, ..._bids].map((e) => e.qty).fold<double>(0.0001, max);
    final t = _activeTicker;
    final up = (t?.changePct ?? 0) >= 0;
    final bestAsk = _asks.isNotEmpty ? _asks.last.price : 0.0;
    final bestBid = _bids.isNotEmpty ? _bids.first.price : 0.0;
    final spreadPct = (bestAsk > 0 && bestBid > 0)
        ? ((bestAsk - bestBid) / bestAsk) * 100
        : 0.0;

    return Container(
      decoration: const BoxDecoration(
        color: _bgPanel,
        border: Border(left: BorderSide(color: _borderCol)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            decoration: const BoxDecoration(
              border: Border(bottom: BorderSide(color: _borderCol)),
            ),
            child: const Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Text(
                  'Order Book',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                Text(
                  'USDT',
                  style: TextStyle(
                    color: Color(0xFF71717A),
                    fontSize: 10,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ],
            ),
          ),
          const Padding(
            padding: EdgeInsets.fromLTRB(10, 6, 10, 4),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Text('Price',
                    style: TextStyle(color: Color(0xFF71717A), fontSize: 9.5)),
                Text('Size',
                    style: TextStyle(color: Color(0xFF71717A), fontSize: 9.5)),
              ],
            ),
          ),
          Expanded(
            child: _asks.isEmpty
                ? const Center(
                    child: Text('Loading asks…',
                        style:
                            TextStyle(color: Color(0xFF52525B), fontSize: 11)))
                : ListView(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    children: _asks
                        .map((a) => _bookRow(a, maxQty, false, rightAlignBar: true))
                        .toList(),
                  ),
          ),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
            decoration: const BoxDecoration(
              color: _bgCanvas,
              border: Border.symmetric(
                horizontal: BorderSide(color: _borderCol),
              ),
            ),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Text(
                  t != null
                      ? '\$${t.price.toStringAsFixed(t.price < 10 ? 4 : 2)}'
                      : '—',
                  style: TextStyle(
                    color: up ? _bull : _bear,
                    fontSize: 13,
                    fontWeight: FontWeight.w800,
                    fontFamily: 'monospace',
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
                Text(
                  'Spread ${spreadPct.toStringAsFixed(3)}%',
                  style: const TextStyle(
                    color: Color(0xFF71717A),
                    fontSize: 9.5,
                    fontFamily: 'monospace',
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: _bids.isEmpty
                ? const Center(
                    child: Text('Loading bids…',
                        style:
                            TextStyle(color: Color(0xFF52525B), fontSize: 11)))
                : ListView(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    children: _bids
                        .map((b) => _bookRow(b, maxQty, true, rightAlignBar: true))
                        .toList(),
                  ),
          ),
        ],
      ),
    );
  }

  Widget _buildBottomPanel({required bool hasDedicatedBook}) {
    final effectiveTab =
        (hasDedicatedBook && _bottomTab == 0) ? 1 : _bottomTab;

    return Container(
      color: _bgPanel,
      child: Column(
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  if (!hasDedicatedBook)
                    _miniTab('Order Book', effectiveTab == 0,
                        () => setState(() => _bottomTab = 0)),
                  _miniTab('Live Trades', effectiveTab == 1,
                      () => setState(() => _bottomTab = 1)),
                  _miniTab('Paper Positions (${_perpPositions.length})',
                      effectiveTab == 2, () => setState(() => _bottomTab = 2)),
                  _miniTab('Paper Trades (${_myTrades.length})',
                      effectiveTab == 3, () => setState(() => _bottomTab = 3)),
                ],
              ),
            ),
          ),
          const Divider(height: 1, color: _borderCol),
          Expanded(
            child: effectiveTab == 0
                ? _buildOrderBookView()
                : effectiveTab == 1
                    ? _buildTradesTable(_recentTrades)
                    : effectiveTab == 2
                        ? _buildPerpPositionsView()
                        : _buildTradesTable(_myTrades),
          ),
        ],
      ),
    );
  }

  Widget _buildOrderBookView() {
    if (_asks.isEmpty && _bids.isEmpty) {
      return const Center(
          child: Text('Loading live Order Book...',
              style: TextStyle(color: Color(0xFF71717A), fontSize: 12)));
    }
    final maxQty =
        [..._asks, ..._bids].map((e) => e.qty).fold<double>(0.0001, max);
    return Row(
      children: [
        Expanded(
          child: ListView(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            children: [
              const Text('BIDS (Buy Orders)',
                  style: TextStyle(
                      color: _bull, fontSize: 10, fontWeight: FontWeight.bold)),
              const SizedBox(height: 4),
              ..._bids.map((b) => _bookRow(b, maxQty, true)),
            ],
          ),
        ),
        const VerticalDivider(width: 1, color: _borderCol),
        Expanded(
          child: ListView(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            children: [
              const Text('ASKS (Sell Orders)',
                  style: TextStyle(
                      color: _bear, fontSize: 10, fontWeight: FontWeight.bold)),
              const SizedBox(height: 4),
              ..._asks.map((a) => _bookRow(a, maxQty, false)),
            ],
          ),
        ),
      ],
    );
  }

  Widget _bookRow(
    OrderBookLevel lvl,
    double maxQty,
    bool isBid, {
    bool rightAlignBar = false,
  }) {
    final ratio = (lvl.qty / maxQty).clamp(0.05, 1.0);
    final col = isBid ? _bull : _bear;
    return Container(
      margin: const EdgeInsets.symmetric(vertical: 1.5),
      child: Stack(
        alignment: rightAlignBar ? Alignment.centerRight : Alignment.centerLeft,
        children: [
          FractionallySizedBox(
            widthFactor: ratio,
            child: Container(
              height: 18,
              decoration: BoxDecoration(
                color: col.withValues(alpha: 0.14),
                borderRadius: BorderRadius.circular(3),
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Text(
                  lvl.price.toStringAsFixed(lvl.price < 10 ? 4 : 2),
                  style: TextStyle(
                    color: col,
                    fontSize: 10.5,
                    fontWeight: FontWeight.w600,
                    fontFamily: 'monospace',
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
                Text(
                  lvl.qty.toStringAsFixed(4),
                  style: const TextStyle(
                    color: Color(0xFFD4D4D8),
                    fontSize: 10.5,
                    fontFamily: 'monospace',
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildTradesTable(List<MarketTrade> list) {
    if (list.isEmpty) {
      return const Center(
          child: Text('No trades yet',
              style: TextStyle(color: Color(0xFF71717A), fontSize: 12)));
    }
    return ListView.builder(
      itemCount: list.length,
      itemBuilder: (context, i) {
        final tr = list[i];
        final col = tr.isBuy ? _bull : _bear;
        return Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
          child: Row(
            children: [
              SizedBox(
                  width: 64,
                  child: Text(tr.time,
                      style: const TextStyle(
                          color: Color(0xFF71717A),
                          fontSize: 10.5,
                          fontFamily: 'monospace'))),
              SizedBox(
                  width: 42,
                  child: Text(tr.isBuy ? 'Buy' : 'Sell',
                      style: TextStyle(
                          color: col,
                          fontSize: 10.5,
                          fontWeight: FontWeight.w700))),
              Expanded(
                  child: Text('\$${_fmtPrice(tr.price)}',
                      style: const TextStyle(
                          color: Colors.white,
                          fontSize: 10.5,
                          fontFamily: 'monospace'))),
              Expanded(
                  child: Text(tr.qty.toStringAsFixed(4),
                      style: const TextStyle(
                          color: Color(0xFFA1A1AA),
                          fontSize: 10.5,
                          fontFamily: 'monospace'))),
              Text('\$${tr.valueUsd.toStringAsFixed(2)}',
                  style: TextStyle(
                      color: col,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w600,
                      fontFamily: 'monospace')),
            ],
          ),
        );
      },
    );
  }

  Widget _buildPerpPositionsView() {
    if (_perpPositions.isEmpty) {
      return const Center(
          child: Text(
              'No open paper positions. Simulated positions do not reach an exchange.',
              style: TextStyle(color: Color(0xFF71717A), fontSize: 12)));
    }
    return ListView.builder(
      itemCount: _perpPositions.length,
      itemBuilder: (context, i) {
        final p = _perpPositions[i];
        final mark =
            _tickers.where((t) => t.symbol == p.symbol).firstOrNull?.price ??
                p.entryPrice;
        final diff = p.isLong ? (mark - p.entryPrice) : (p.entryPrice - mark);
        final pnl = (diff / p.entryPrice) * p.sizeUsd;
        final roe = (pnl / p.marginUsd) * 100;
        final pnlCol = pnl >= 0 ? _bull : _bear;

        return Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          decoration: const BoxDecoration(
              border: Border(bottom: BorderSide(color: _borderCol))),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text('Paper ${p.symbol}-PERP',
                            style: const TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.bold,
                                fontSize: 12)),
                        const SizedBox(width: 6),
                        Text(
                          '${p.isLong ? "LONG" : "SHORT"} ${p.leverage}x',
                          style: TextStyle(
                              color: p.isLong ? _bull : _bear,
                              fontSize: 11,
                              fontWeight: FontWeight.bold),
                        ),
                      ],
                    ),
                    Text(
                      'Size: \$${p.sizeUsd.toStringAsFixed(0)} • Entry: \$${_fmtPrice(p.entryPrice)} • Liq: \$${_fmtPrice(p.liqPrice)}',
                      style: const TextStyle(
                          color: Color(0xFFA1A1AA),
                          fontSize: 10,
                          fontFamily: 'monospace'),
                    ),
                  ],
                ),
              ),
              Column(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Text(
                      '${pnl >= 0 ? '+' : ''}\$${pnl.toStringAsFixed(2)} (${roe.toStringAsFixed(1)}%)',
                      style: TextStyle(
                          color: pnlCol,
                          fontWeight: FontWeight.bold,
                          fontSize: 11,
                          fontFamily: 'monospace')),
                  const SizedBox(height: 4),
                  InkWell(
                    onTap: () => _closePerpPosition(p),
                    child: const Text('Close Position',
                        style: TextStyle(
                            color: Color(0xFF38BDF8),
                            fontSize: 10,
                            fontWeight: FontWeight.bold)),
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildRightExecutionPanel({bool scrollable = true}) {
    final price = _activeTicker?.price ?? 0;
    final margin = double.tryParse(_amountCtrl.text.trim()) ?? 0;
    final orderVal = _isPerpsMode ? (margin * _leverage) : margin;
    final liqEst = _calcLiqPrice(price, _leverage, _isLongOrBuy);

    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 7),
          decoration: BoxDecoration(
            color: _gold.withValues(alpha: 0.08),
            borderRadius: BorderRadius.circular(8),
            border: Border.all(color: _gold.withValues(alpha: 0.25)),
          ),
          child: const Text(
            'Paper trading simulation only. No live orders, deposits, or settlements are available.',
            style: TextStyle(color: _gold, fontSize: 10, height: 1.35),
          ),
        ),
        const SizedBox(height: 10),
        Container(
          padding: const EdgeInsets.all(3),
          decoration: BoxDecoration(
            color: _bgCanvas,
            borderRadius: BorderRadius.circular(10),
            border: Border.all(color: _borderCol),
          ),
          child: Row(
            children: [
              _orderSideBtn(
                _isPerpsMode ? 'Long' : 'Buy',
                _isLongOrBuy,
                _bull,
                () => setState(() => _isLongOrBuy = true),
              ),
              const SizedBox(width: 4),
              _orderSideBtn(
                _isPerpsMode ? 'Short' : 'Sell',
                !_isLongOrBuy,
                _bear,
                () => setState(() => _isLongOrBuy = false),
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            const Text('Demo balance',
                style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 11)),
            Text(
              '\$${_paperUsdt.toStringAsFixed(2)}',
              style: const TextStyle(
                color: Colors.white,
                fontSize: 11.5,
                fontWeight: FontWeight.w700,
                fontFamily: 'monospace',
                fontFeatures: [FontFeature.tabularFigures()],
              ),
            ),
          ],
        ),
        const SizedBox(height: 7),
        TextField(
          controller: _amountCtrl,
          keyboardType: const TextInputType.numberWithOptions(decimal: true),
          onChanged: (_) => setState(() {}),
          style: const TextStyle(
            color: Colors.white,
            fontSize: 14,
            fontWeight: FontWeight.w700,
            fontFamily: 'monospace',
          ),
          decoration: InputDecoration(
            isDense: true,
            labelText: 'Margin Amount',
            labelStyle: const TextStyle(color: Color(0xFF71717A), fontSize: 11),
            suffixText: 'USDT',
            suffixStyle: const TextStyle(
              color: Color(0xFFA1A1AA),
              fontSize: 11,
              fontWeight: FontWeight.w700,
            ),
            filled: true,
            fillColor: _bgCanvas,
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(10),
              borderSide: const BorderSide(color: _borderCol),
            ),
            enabledBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(10),
              borderSide: const BorderSide(color: _borderCol),
            ),
            focusedBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(10),
              borderSide: BorderSide(color: _isLongOrBuy ? _bull : _bear),
            ),
          ),
        ),
        const SizedBox(height: 8),
        Row(
          children: [
            _pctBtn('25%', 0.25),
            const SizedBox(width: 5),
            _pctBtn('50%', 0.50),
            const SizedBox(width: 5),
            _pctBtn('75%', 0.75),
            const SizedBox(width: 5),
            _pctBtn('MAX', 1.0),
          ],
        ),
        const SizedBox(height: 12),
        if (_isPerpsMode) ...[
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Text('Leverage',
                  style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 11)),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                decoration: BoxDecoration(
                  color: _bgCanvas,
                  borderRadius: BorderRadius.circular(6),
                  border: Border.all(color: _bull.withValues(alpha: 0.4)),
                ),
                child: Text(
                  '${_leverage}x',
                  style: const TextStyle(
                    color: _bull,
                    fontSize: 11,
                    fontWeight: FontWeight.w800,
                    fontFamily: 'monospace',
                  ),
                ),
              ),
            ],
          ),
          Slider(
            value: _leverage.toDouble(),
            min: 1,
            max: 40,
            divisions: 39,
            activeColor: _isLongOrBuy ? _bull : _bear,
            inactiveColor: _borderCol,
            onChanged: (v) => setState(() => _leverage = v.round()),
          ),
          Wrap(
            spacing: 5,
            runSpacing: 5,
            children: [1, 5, 10, 20, 40].map((lev) {
              final active = _leverage == lev;
              return InkWell(
                onTap: () => setState(() => _leverage = lev),
                borderRadius: BorderRadius.circular(6),
                child: Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                  decoration: BoxDecoration(
                    color: active ? _bgRaised : _bgCanvas,
                    borderRadius: BorderRadius.circular(6),
                    border: Border.all(
                      color: active ? _bull : _borderCol,
                    ),
                  ),
                  child: Text(
                    '${lev}x',
                    style: TextStyle(
                      color: active ? _bull : const Color(0xFFA1A1AA),
                      fontSize: 10,
                      fontWeight: FontWeight.w700,
                      fontFamily: 'monospace',
                    ),
                  ),
                ),
              );
            }).toList(),
          ),
          const SizedBox(height: 12),
          Container(
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: _bgCanvas,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: _borderCol),
            ),
            child: Column(
              children: [
                _infoRow(
                  'Liquidation Price Est.',
                  liqEst > 0 ? '\$${_fmtPrice(liqEst)}' : 'N/A',
                  _gold,
                ),
                const SizedBox(height: 6),
                _infoRow(
                  'Simulated position value',
                  '\$${orderVal.toStringAsFixed(2)}',
                  Colors.white,
                ),
              ],
            ),
          ),
        ],
        const SizedBox(height: 14),
        ElevatedButton(
          onPressed: _executeOrder,
          style: ElevatedButton.styleFrom(
            backgroundColor: _isLongOrBuy ? _bull : _bear,
            foregroundColor: _bgCanvas,
            elevation: 0,
            padding: const EdgeInsets.symmetric(vertical: 13),
            shape:
                RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
          ),
          child: Text(
            'Simulate Paper ${_isPerpsMode ? (_isLongOrBuy ? "Long" : "Short") : (_isLongOrBuy ? "Buy" : "Sell")} $_baseCoin',
            style: const TextStyle(fontWeight: FontWeight.w800, fontSize: 12.5),
          ),
        ),
        const Padding(
          padding: EdgeInsets.symmetric(vertical: 7),
          child: Text(
            'Simulation only • fees and gas are not calculated',
            textAlign: TextAlign.center,
            style: TextStyle(color: Color(0xFF71717A), fontSize: 10),
          ),
        ),
      ],
    );

    return Container(
      decoration: const BoxDecoration(
        color: _bgPanel,
        border: Border(left: BorderSide(color: _borderCol)),
      ),
      padding: const EdgeInsets.all(12),
      child: scrollable ? SingleChildScrollView(child: content) : content,
    );
  }

  Widget _pctBtn(String label, double fraction) {
    return Expanded(
      child: InkWell(
        onTap: () => _applyMarginPercent(fraction),
        borderRadius: BorderRadius.circular(6),
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 5),
          decoration: BoxDecoration(
            color: _bgCanvas,
            borderRadius: BorderRadius.circular(6),
            border: Border.all(color: _borderCol),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            style: const TextStyle(
              color: Color(0xFFA1A1AA),
              fontSize: 10,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
            ),
          ),
        ),
      ),
    );
  }

  Widget _infoRow(String label, String val, Color col) {
    return Row(
      children: [
        Expanded(
          child: Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: Color(0xFF71717A), fontSize: 10.5),
          ),
        ),
        const SizedBox(width: 8),
        Text(
          val,
          style: TextStyle(
            color: col,
            fontSize: 11,
            fontWeight: FontWeight.w700,
            fontFamily: 'monospace',
          ),
        ),
      ],
    );
  }

  Widget _miniTab(String label, bool active, VoidCallback onTap) {
    return GestureDetector(
      onTap: onTap,
      child: Container(
        margin: const EdgeInsets.only(right: 12),
        padding: const EdgeInsets.only(bottom: 4),
        decoration: BoxDecoration(
          border: Border(
            bottom: BorderSide(
              color: active ? _bull : Colors.transparent,
              width: 2,
            ),
          ),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: active ? Colors.white : const Color(0xFF71717A),
            fontSize: 11,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  Widget _orderSideBtn(
    String label,
    bool active,
    Color col,
    VoidCallback onTap,
  ) {
    return Expanded(
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 8),
          decoration: BoxDecoration(
            color: active ? col : Colors.transparent,
            borderRadius: BorderRadius.circular(8),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            style: TextStyle(
              color: active ? _bgCanvas : const Color(0xFFA1A1AA),
              fontWeight: FontWeight.w800,
              fontSize: 12,
            ),
          ),
        ),
      ),
    );
  }
}