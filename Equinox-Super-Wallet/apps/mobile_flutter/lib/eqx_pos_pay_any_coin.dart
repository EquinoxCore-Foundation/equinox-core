import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'services/swap_aggregator_service.dart';
import 'services/network_controller.dart';
import 'eqx_multichain_vault.dart';

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  DATA MODELS
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// A single POS payment transaction record.
class PosTransactionRecord {
  final String id;
  final DateTime timestamp;
  final String payCoin;
  final double payAmount;
  final double merchantUsdtAmount;
  final String merchantAddress;
  final String provider;
  final double feePct;
  final double feeAmount;
  final String? memo;
  final String status; // 'completed', 'pending', 'failed'

  const PosTransactionRecord({
    required this.id,
    required this.timestamp,
    required this.payCoin,
    required this.payAmount,
    required this.merchantUsdtAmount,
    required this.merchantAddress,
    required this.provider,
    required this.feePct,
    required this.feeAmount,
    this.memo,
    required this.status,
  });
}

/// In-memory transaction history for POS payments.
class PosTransactionHistory {
  static final List<PosTransactionRecord> _history = [];
  static bool _registered = false;

  static void _ensureRegistered() {
    if (_registered) return;
    _registered = true;
    NetworkController.instance.registerCacheClearHook(clear);
  }

  static void addTransaction(PosTransactionRecord tx) {
    _ensureRegistered();
    _history.insert(0, tx);
  }

  static void clear() {
    _history.clear();
  }

  static List<PosTransactionRecord> get transactions =>
      List.unmodifiable(_history);
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  MERCHANT: Generate a "Pay X USDT" QR
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

class EqxMerchantPayQrSheet extends StatefulWidget {
  const EqxMerchantPayQrSheet({super.key});

  @override
  State<EqxMerchantPayQrSheet> createState() => _EqxMerchantPayQrSheetState();
}

class _EqxMerchantPayQrSheetState extends State<EqxMerchantPayQrSheet> {
  final TextEditingController _amountCtrl =
      TextEditingController(text: '10.00');
  final TextEditingController _memoCtrl = TextEditingController();
  MultiChainAddresses? _addrs;
  String? _addrError;
  bool _checking = false;

  @override
  void initState() {
    super.initState();
    _initAddr();
  }

  @override
  void dispose() {
    _amountCtrl.dispose();
    _memoCtrl.dispose();
    super.dispose();
  }

  Future<void> _initAddr() async {
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs = await EqxMultiChainVault.deriveAddresses(seed);
      if (mounted) {
        setState(() {
          _addrs = addrs;
          _addrError = null;
        });
      }
    } catch (error) {
      if (mounted) {
        setState(() {
          _addrs = null;
          _addrError = 'Address blocked: $error';
        });
      }
    }
  }

  String get _merchantAddr => _addrError == null ? (_addrs?.evmAddress ?? '') : '';

  String get _paymentUri {
    if (_merchantAddr.isEmpty) return '';
    final amt = _amountCtrl.text.trim();
    final memo = Uri.encodeComponent(_memoCtrl.text.trim());
    return 'equinox-pay:USDT:$_merchantAddr?amount=$amt&receiveToken=USDT${memo.isNotEmpty ? '&memo=$memo' : ''}';
  }

  Future<void> _checkPayment() async {
    if (_addrs == null) return;
    setState(() => _checking = true);
    try {
      final list = await EqxMultiChainVault.fetchAllBalances(_addrs!);
      final eth = list.where((b) => b.symbol == 'ETH').firstOrNull;
      if (mounted) {
        setState(() => _checking = false);
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              'Merchant EVM balance: ${eth?.balance ?? "0"} ETH — USDT arrives on-chain after swap settlement.',
            ),
            backgroundColor: const Color(0xFF059669),
          ),
        );
      }
    } catch (_) {
      if (mounted) setState(() => _checking = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: EdgeInsets.fromLTRB(
          20, 16, 20, MediaQuery.of(context).viewInsets.bottom + 24),
      decoration: const BoxDecoration(
        color: Color(0xFF090E1A),
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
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
            const Row(
              children: [
                Icon(Icons.storefront_rounded,
                    color: Color(0xFF00E5A0), size: 22),
                SizedBox(width: 10),
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('POS — Accept Any Coin',
                        style: TextStyle(
                            color: Colors.white,
                            fontSize: 17,
                            fontWeight: FontWeight.w700)),
                    Text('Merchant always receives USDT',
                        style:
                            TextStyle(color: Color(0xFF00E5A0), fontSize: 11)),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 20),
            TextField(
              controller: _amountCtrl,
              keyboardType:
                  const TextInputType.numberWithOptions(decimal: true),
              onChanged: (_) => setState(() {}),
              style: const TextStyle(
                  color: Colors.white,
                  fontSize: 24,
                  fontWeight: FontWeight.w700),
              decoration: InputDecoration(
                prefixIcon: const Icon(Icons.attach_money,
                    color: Color(0xFF00E5A0), size: 22),
                suffixText: 'USDT',
                suffixStyle: const TextStyle(
                    color: Color(0xFF26A17B),
                    fontWeight: FontWeight.w700,
                    fontSize: 16),
                hintText: '0.00',
                hintStyle: const TextStyle(color: Colors.white24, fontSize: 24),
                filled: true,
                fillColor: const Color(0xFF111827),
                border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
                enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
                focusedBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF00E5A0))),
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              controller: _memoCtrl,
              onChanged: (_) => setState(() {}),
              style: const TextStyle(color: Colors.white, fontSize: 13),
              decoration: InputDecoration(
                prefixIcon: const Icon(Icons.edit_note,
                    color: Colors.white38, size: 20),
                hintText: 'Note / Invoice (optional)',
                hintStyle: const TextStyle(color: Colors.white38, fontSize: 12),
                filled: true,
                fillColor: const Color(0xFF111827),
                border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(14),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
                enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(14),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
              ),
            ),
            const SizedBox(height: 18),
            // QR Code
            if (_addrError != null)
              Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: Colors.redAccent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(14),
                  border: Border.all(color: Colors.redAccent),
                ),
                child: Text(
                  _addrError!,
                  textAlign: TextAlign.center,
                  style: const TextStyle(color: Colors.redAccent, fontSize: 12),
                ),
              )
            else if (_paymentUri.isEmpty)
              const Center(
                child: Padding(
                  padding: EdgeInsets.all(24),
                  child: CircularProgressIndicator(),
                ),
              )
            else
              Center(
                child: Container(
                  padding: const EdgeInsets.all(14),
                  decoration: BoxDecoration(
                    color: Colors.white,
                    borderRadius: BorderRadius.circular(20),
                  ),
                  child: Stack(
                    alignment: Alignment.center,
                    children: [
                      QrImageView(
                        data: _paymentUri,
                        version: QrVersions.auto,
                        size: 200,
                        errorCorrectionLevel: QrErrorCorrectLevel.H,
                        eyeStyle: const QrEyeStyle(
                            eyeShape: QrEyeShape.circle,
                            color: Color(0xFF08090C)),
                        dataModuleStyle: const QrDataModuleStyle(
                            dataModuleShape: QrDataModuleShape.circle,
                            color: Color(0xFF08090C)),
                      ),
                      Container(
                        width: 44,
                        height: 44,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          gradient: const LinearGradient(
                              colors: [Color(0xFF26A17B), Color(0xFF00E5A0)]),
                          border: Border.all(color: Colors.white, width: 3.5),
                        ),
                        alignment: Alignment.center,
                        child: const Text('USDT',
                            style: TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.w900,
                                fontSize: 8)),
                      ),
                    ],
                  ),
                ),
              ),
            const SizedBox(height: 14),
            Center(
              child: Text(
                '\$${_amountCtrl.text.trim().isEmpty ? "0" : _amountCtrl.text.trim()} USDT',
                style: const TextStyle(
                    color: Colors.white,
                    fontSize: 20,
                    fontWeight: FontWeight.w700),
              ),
            ),
            const SizedBox(height: 4),
            const Center(
              child: Text(
                'Customer scans & pays with any crypto',
                style: TextStyle(color: Color(0xFF8A919E), fontSize: 12),
              ),
            ),
            const SizedBox(height: 16),
            Row(
              children: [
                Expanded(
                  child: OutlinedButton.icon(
                    onPressed: _paymentUri.isEmpty
                        ? null
                        : () {
                            Clipboard.setData(ClipboardData(text: _paymentUri));
                            HapticFeedback.lightImpact();
                            ScaffoldMessenger.of(context).showSnackBar(
                              const SnackBar(
                                  content: Text('Payment link copied!')),
                            );
                          },
                    icon: const Icon(Icons.copy, size: 16),
                    label: const Text('Copy Link',
                        style: TextStyle(fontWeight: FontWeight.w700)),
                    style: OutlinedButton.styleFrom(
                      foregroundColor: const Color(0xFF00E5A0),
                      side: const BorderSide(color: Color(0xFF00E5A0)),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: ElevatedButton.icon(
                    onPressed: _checking ? null : _checkPayment,
                    icon: _checking
                        ? const SizedBox(
                            width: 14,
                            height: 14,
                            child: CircularProgressIndicator(
                                strokeWidth: 2, color: Color(0xFF08090C)))
                        : const Icon(Icons.check_circle_outline, size: 16),
                    label: const Text('Check Status',
                        style: TextStyle(fontWeight: FontWeight.w700)),
                    style: ElevatedButton.styleFrom(
                      backgroundColor: const Color(0xFF00E5A0),
                      foregroundColor: const Color(0xFF08090C),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  CUSTOMER ENTRY POINT: Scan / Paste Merchant QR
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Parsed data from an equinox-pay QR URI.
class _ParsedPaymentQr {
  final String merchantAddress;
  final double amountUsdt;
  final String? memo;

  const _ParsedPaymentQr({
    required this.merchantAddress,
    required this.amountUsdt,
    this.memo,
  });
}

/// Entry-point sheet: paste or type a merchant QR URI, then navigate to pay.
class EqxPosPayEntrySheet extends StatefulWidget {
  const EqxPosPayEntrySheet({super.key});

  @override
  State<EqxPosPayEntrySheet> createState() => _EqxPosPayEntrySheetState();
}

class _EqxPosPayEntrySheetState extends State<EqxPosPayEntrySheet> {
  final TextEditingController _uriCtrl = TextEditingController();
  String? _error;

  @override
  void dispose() {
    _uriCtrl.dispose();
    super.dispose();
  }

  /// Parse `equinox-pay:USDT:{address}?amount={amt}&receiveToken=USDT&memo={m}`
  _ParsedPaymentQr? _parseUri(String raw) {
    final trimmed = raw.trim();
    if (!trimmed.startsWith('equinox-pay:')) return null;

    // Strip scheme prefix
    final body = trimmed.substring('equinox-pay:'.length);

    // Expected: USDT:{address}?amount=...
    final qIdx = body.indexOf('?');
    final pathPart = qIdx >= 0 ? body.substring(0, qIdx) : body;
    final queryPart = qIdx >= 0 ? body.substring(qIdx + 1) : '';

    // pathPart = "USDT:{address}"
    final colonIdx = pathPart.indexOf(':');
    if (colonIdx < 0) return null;

    final token = pathPart.substring(0, colonIdx).toUpperCase();
    if (token != 'USDT') return null;

    final address = pathPart.substring(colonIdx + 1);
    if (address.isEmpty) return null;

    // Parse query params
    final params = Uri.splitQueryString(queryPart);
    final amountStr = params['amount'] ?? '';
    final amount = double.tryParse(amountStr);
    if (amount == null || amount <= 0) return null;

    final memo = params['memo'];
    final decodedMemo =
        memo != null && memo.isNotEmpty ? Uri.decodeComponent(memo) : null;

    return _ParsedPaymentQr(
      merchantAddress: address,
      amountUsdt: amount,
      memo: decodedMemo,
    );
  }

  Future<void> _pasteFromClipboard() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    if (data?.text != null && data!.text!.isNotEmpty) {
      _uriCtrl.text = data.text!;
      setState(() => _error = null);
      _tryProceed();
    }
  }

  void _tryProceed() {
    final parsed = _parseUri(_uriCtrl.text);
    if (parsed == null) {
      setState(() => _error =
          'Invalid QR. Expected format: equinox-pay:USDT:{address}?amount={amt}');
      return;
    }
    setState(() => _error = null);
    // Close this sheet and open the customer pay sheet
    Navigator.of(context).pop();
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => EqxCustomerPayAnyCoinSheet(
        merchantUsdtAmount: parsed.amountUsdt,
        merchantAddress: parsed.merchantAddress,
        memo: parsed.memo,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: EdgeInsets.fromLTRB(
          20, 16, 20, MediaQuery.of(context).viewInsets.bottom + 24),
      decoration: const BoxDecoration(
        color: Color(0xFF090E1A),
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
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
            const Row(
              children: [
                Icon(Icons.qr_code_scanner_rounded,
                    color: Color(0xFF00E5A0), size: 22),
                SizedBox(width: 10),
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Scan Merchant QR',
                        style: TextStyle(
                            color: Colors.white,
                            fontSize: 17,
                            fontWeight: FontWeight.w700)),
                    Text('Pay with any coin → Merchant gets USDT',
                        style:
                            TextStyle(color: Color(0xFF00E5A0), fontSize: 11)),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 20),

            // QR URI input
            TextField(
              controller: _uriCtrl,
              onChanged: (_) => setState(() => _error = null),
              maxLines: 3,
              style: const TextStyle(
                  color: Colors.white, fontSize: 13, fontFamily: 'monospace'),
              decoration: InputDecoration(
                prefixIcon: const Padding(
                  padding: EdgeInsets.only(bottom: 36),
                  child:
                      Icon(Icons.link_rounded, color: Colors.white38, size: 20),
                ),
                hintText: 'Paste merchant payment QR code...',
                hintStyle: const TextStyle(color: Colors.white38, fontSize: 12),
                filled: true,
                fillColor: const Color(0xFF111827),
                border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
                enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF1F2937))),
                focusedBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(16),
                    borderSide: const BorderSide(color: Color(0xFF00E5A0))),
              ),
            ),

            if (_error != null) ...[
              const SizedBox(height: 10),
              Container(
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: Colors.redAccent.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(
                      color: Colors.redAccent.withValues(alpha: 0.5)),
                ),
                child: Row(
                  children: [
                    const Icon(Icons.error_outline,
                        color: Colors.redAccent, size: 18),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(_error!,
                          style: const TextStyle(
                              color: Colors.redAccent, fontSize: 11)),
                    ),
                  ],
                ),
              ),
            ],

            const SizedBox(height: 14),

            Row(
              children: [
                Expanded(
                  child: OutlinedButton.icon(
                    onPressed: _pasteFromClipboard,
                    icon: const Icon(Icons.content_paste_rounded, size: 16),
                    label: const Text('Paste from Clipboard',
                        style: TextStyle(fontWeight: FontWeight.w700)),
                    style: OutlinedButton.styleFrom(
                      foregroundColor: const Color(0xFF00E5A0),
                      side: const BorderSide(color: Color(0xFF00E5A0)),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: ElevatedButton.icon(
                    onPressed:
                        _uriCtrl.text.trim().isNotEmpty ? _tryProceed : null,
                    icon: const Icon(Icons.arrow_forward_rounded, size: 16),
                    label: const Text('Proceed',
                        style: TextStyle(fontWeight: FontWeight.w700)),
                    style: ElevatedButton.styleFrom(
                      backgroundColor: const Color(0xFF00E5A0),
                      foregroundColor: const Color(0xFF08090C),
                      disabledBackgroundColor:
                          const Color(0xFF00E5A0).withValues(alpha: 0.3),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                  ),
                ),
              ],
            ),

            const SizedBox(height: 20),
            // Transaction History preview
            if (PosTransactionHistory.transactions.isNotEmpty) ...[
              const Row(
                children: [
                  Icon(Icons.receipt_long_rounded,
                      color: Colors.white54, size: 16),
                  SizedBox(width: 6),
                  Text('Recent POS Payments',
                      style: TextStyle(
                          color: Colors.white54,
                          fontSize: 12,
                          fontWeight: FontWeight.w600)),
                ],
              ),
              const SizedBox(height: 8),
              ...PosTransactionHistory.transactions
                  .take(3)
                  .map((tx) => _buildHistoryTile(tx)),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildHistoryTile(PosTransactionRecord tx) {
    return Container(
      margin: const EdgeInsets.only(bottom: 6),
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: const Color(0xFF13151C),
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: Colors.white.withValues(alpha: 0.06)),
      ),
      child: InkWell(
        onTap: () {
          showModalBottomSheet<void>(
            context: context,
            isScrollControlled: true,
            backgroundColor: Colors.transparent,
            builder: (_) => PosReceiptSheet(tx: tx),
          );
        },
        child: Row(
          children: [
            Container(
              width: 36,
              height: 36,
              decoration: BoxDecoration(
                color: const Color(0xFF059669).withValues(alpha: 0.16),
                shape: BoxShape.circle,
              ),
              child: const Icon(Icons.check_rounded,
                  color: Color(0xFF10B981), size: 18),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    '${tx.payAmount.toStringAsFixed(4)} ${tx.payCoin} → \$${tx.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                    style: const TextStyle(
                        color: Colors.white,
                        fontSize: 12,
                        fontWeight: FontWeight.w600),
                  ),
                  Text(
                    '${tx.timestamp.day}/${tx.timestamp.month}/${tx.timestamp.year} ${tx.timestamp.hour.toString().padLeft(2, '0')}:${tx.timestamp.minute.toString().padLeft(2, '0')}',
                    style:
                        const TextStyle(color: Color(0xFF6B7280), fontSize: 10),
                  ),
                ],
              ),
            ),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
              decoration: BoxDecoration(
                color: const Color(0xFF059669).withValues(alpha: 0.16),
                borderRadius: BorderRadius.circular(8),
              ),
              child: Text(tx.status,
                  style: const TextStyle(
                      color: Color(0xFF10B981),
                      fontSize: 9,
                      fontWeight: FontWeight.w700)),
            ),
          ],
        ),
      ),
    );
  }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  CUSTOMER: Pay with Any Coin → merchant gets USDT
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

class EqxCustomerPayAnyCoinSheet extends StatefulWidget {
  final double merchantUsdtAmount;
  final String merchantAddress;
  final String? memo;

  const EqxCustomerPayAnyCoinSheet({
    super.key,
    required this.merchantUsdtAmount,
    required this.merchantAddress,
    this.memo,
  });

  @override
  State<EqxCustomerPayAnyCoinSheet> createState() =>
      _EqxCustomerPayAnyCoinSheetState();
}

class _EqxCustomerPayAnyCoinSheetState
    extends State<EqxCustomerPayAnyCoinSheet> {
  String _selectedCoin = 'SOL';
  SwapQuote? _quote;
  bool _loading = false;
  Timer? _debounce;

  static const List<String> _payCoins = ['EQX', 'SOL', 'BNB', 'USDT'];

  @override
  void initState() {
    super.initState();
    _fetchQuote();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    super.dispose();
  }

  void _selectCoin(String sym) {
    setState(() {
      _selectedCoin = sym;
      _quote = null;
    });
    _fetchQuote();
  }

  Future<void> _fetchQuote() async {
    setState(() => _loading = true);
    try {
      final quote = await SwapAggregatorService.getPosPaymentQuote(
        payCoin: _selectedCoin,
        merchantUsdtAmount: widget.merchantUsdtAmount,
      );
      if (!mounted) return;
      setState(() {
        _quote = quote;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _quote = null;
      });
    }
  }

  double get _liveRate {
    if (_quote == null || _quote!.inputAmount <= 0) return 0;
    return _quote!.estimatedOutput / _quote!.inputAmount;
  }

  void _showPaymentUnavailable() {
    ScaffoldMessenger.of(context).showSnackBar(
      const SnackBar(
        behavior: SnackBarBehavior.floating,
        content: Text(
          'Payment unavailable: this quote is preview-only. Signing, broadcast, '
          'and settlement verification are not supported here.',
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: EdgeInsets.fromLTRB(
          18, 14, 18, MediaQuery.of(context).viewInsets.bottom + 20),
      decoration: const BoxDecoration(
        color: Color(0xFF090E1A),
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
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
            // Header
            Row(
              children: [
                const Icon(Icons.payment_rounded,
                    color: Color(0xFF00E5A0), size: 22),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Text('Pay with Any Coin',
                          style: TextStyle(
                              color: Colors.white,
                              fontSize: 17,
                              fontWeight: FontWeight.w700)),
                      Text(
                        'Merchant receives \$${widget.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                        style: const TextStyle(
                            color: Color(0xFF00E5A0), fontSize: 11),
                      ),
                    ],
                  ),
                ),
              ],
            ),

            // Show memo if present
            if (widget.memo != null && widget.memo!.isNotEmpty) ...[
              const SizedBox(height: 10),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                decoration: BoxDecoration(
                  color: const Color(0xFF111827),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: const Color(0xFF1F2937)),
                ),
                child: Row(
                  children: [
                    const Icon(Icons.edit_note,
                        color: Colors.white38, size: 16),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(widget.memo!,
                          style: const TextStyle(
                              color: Colors.white70, fontSize: 12)),
                    ),
                  ],
                ),
              ),
            ],

            const SizedBox(height: 18),

            // Amount display
            Container(
              padding: const EdgeInsets.all(16),
              decoration: BoxDecoration(
                color: const Color(0xFF111827),
                borderRadius: BorderRadius.circular(16),
                border: Border.all(
                    color: const Color(0xFF00E5A0).withValues(alpha: 0.3)),
              ),
              child: Column(
                children: [
                  const Text('Payment Amount',
                      style: TextStyle(color: Colors.white54, fontSize: 12)),
                  const SizedBox(height: 6),
                  Text(
                    '\$${widget.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                    style: const TextStyle(
                        color: Color(0xFF00E5A0),
                        fontSize: 28,
                        fontWeight: FontWeight.w800),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 16),

            // Coin selector
            const Text('Pay With:',
                style: TextStyle(
                    color: Colors.white70,
                    fontSize: 13,
                    fontWeight: FontWeight.w600)),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: _payCoins.map((sym) {
                final active = _selectedCoin == sym;
                return GestureDetector(
                  onTap: () => _selectCoin(sym),
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                        horizontal: 16, vertical: 10),
                    decoration: BoxDecoration(
                      color: active
                          ? const Color(0xFF00E5A0).withValues(alpha: 0.16)
                          : const Color(0xFF13151C),
                      borderRadius: BorderRadius.circular(12),
                      border: Border.all(
                        color: active
                            ? const Color(0xFF00E5A0)
                            : Colors.white.withValues(alpha: 0.08),
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Container(
                          width: 20,
                          height: 20,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: _coinColor(sym).withValues(alpha: 0.2),
                          ),
                          alignment: Alignment.center,
                          child: Text(
                            sym.length > 3 ? sym.substring(0, 3) : sym,
                            style: TextStyle(
                              color: _coinColor(sym),
                              fontSize: 7,
                              fontWeight: FontWeight.w900,
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        Text(
                          sym,
                          style: TextStyle(
                            color: active
                                ? const Color(0xFF00E5A0)
                                : Colors.white70,
                            fontWeight: FontWeight.w700,
                            fontSize: 13,
                          ),
                        ),
                      ],
                    ),
                  ),
                );
              }).toList(),
            ),
            const SizedBox(height: 16),

            // Quote / Loading
            if (_loading)
              const Padding(
                padding: EdgeInsets.symmetric(vertical: 14),
                child: Center(
                  child: SizedBox(
                    width: 20,
                    height: 20,
                    child: CircularProgressIndicator(
                        strokeWidth: 2, color: Color(0xFF00E5A0)),
                  ),
                ),
              )
            else if (_quote != null)
              Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: const Color(0xFF13151C),
                  borderRadius: BorderRadius.circular(14),
                  border:
                      Border.all(color: Colors.white.withValues(alpha: 0.06)),
                ),
                child: Column(
                  children: [
                    // You Pay row
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        const Text('You Pay',
                            style:
                                TextStyle(color: Colors.white54, fontSize: 12)),
                        Text(
                          '${_quote!.inputAmount.toStringAsFixed(6)} $_selectedCoin',
                          style: const TextStyle(
                              color: Colors.white,
                              fontSize: 16,
                              fontWeight: FontWeight.w700),
                        ),
                      ],
                    ),
                    const SizedBox(height: 8),

                    // Live Rate row
                    if (_selectedCoin != 'USDT')
                      Padding(
                        padding: const EdgeInsets.only(bottom: 8),
                        child: Row(
                          mainAxisAlignment: MainAxisAlignment.spaceBetween,
                          children: [
                            const Text('Live Rate',
                                style: TextStyle(
                                    color: Colors.white54, fontSize: 12)),
                            Text(
                              '1 $_selectedCoin ≈ ${_liveRate > 0 ? _liveRate.toStringAsFixed(4) : "—"} USDT',
                              style: const TextStyle(
                                  color: Colors.white70, fontSize: 12),
                            ),
                          ],
                        ),
                      ),

                    // Platform Fee row
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        const Text('Platform Fee',
                            style:
                                TextStyle(color: Colors.white54, fontSize: 12)),
                        Text(
                          '${_quote!.platformFeePct.toStringAsFixed(2)}%  (${_quote!.platformFeeAmount.toStringAsFixed(6)} $_selectedCoin)',
                          style: const TextStyle(
                              color: Color(0xFF10B981), fontSize: 12),
                        ),
                      ],
                    ),
                    const SizedBox(height: 8),

                    // Merchant Gets row
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        const Text('Merchant Gets',
                            style:
                                TextStyle(color: Colors.white54, fontSize: 12)),
                        Text(
                          '\$${widget.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                          style: const TextStyle(
                              color: Color(0xFF00E5A0),
                              fontSize: 14,
                              fontWeight: FontWeight.w700),
                        ),
                      ],
                    ),
                    const Divider(height: 20, color: Colors.white12),

                    // Guarantee badge
                    Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 10, vertical: 8),
                      decoration: BoxDecoration(
                        color: const Color(0xFF059669).withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(
                            color:
                                const Color(0xFF059669).withValues(alpha: 0.4)),
                      ),
                      child: Row(
                        children: [
                          const Icon(Icons.verified_rounded,
                              color: Color(0xFF10B981), size: 16),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              'Merchant receives exactly \$${widget.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                              style: const TextStyle(
                                  color: Color(0xFF10B981),
                                  fontSize: 11,
                                  fontWeight: FontWeight.w600),
                            ),
                          ),
                        ],
                      ),
                    ),

                    const SizedBox(height: 10),

                    // Provider & timing
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        Row(
                          children: [
                            Container(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 6, vertical: 3),
                              decoration: BoxDecoration(
                                color: _providerColor(_quote!.provider)
                                    .withValues(alpha: 0.16),
                                borderRadius: BorderRadius.circular(6),
                              ),
                              child: Text(_quote!.providerLabel,
                                  style: TextStyle(
                                      color: _providerColor(_quote!.provider),
                                      fontSize: 10,
                                      fontWeight: FontWeight.w700)),
                            ),
                            if (!_quote!.isLive) ...[
                              const SizedBox(width: 6),
                              const Text('Preview',
                                  style: TextStyle(
                                      color: Color(0xFFF59E0B), fontSize: 10)),
                            ],
                          ],
                        ),
                        Text(
                          _quote!.estimatedTime,
                          style: const TextStyle(
                              color: Colors.white54, fontSize: 11),
                        ),
                      ],
                    ),
                  ],
                ),
              ),

            const SizedBox(height: 16),
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: const Color(0xFFF59E0B).withValues(alpha: 0.12),
                borderRadius: BorderRadius.circular(12),
                border: Border.all(
                    color: const Color(0xFFF59E0B).withValues(alpha: 0.35)),
              ),
              child: const Text(
                'Preview only. This screen cannot sign or broadcast a payment '
                'or verify settlement.',
                textAlign: TextAlign.center,
                style: TextStyle(color: Color(0xFFFBBF24), fontSize: 12),
              ),
            ),
            const SizedBox(height: 12),
            ElevatedButton(
              onPressed:
                  _quote != null && !_loading ? _showPaymentUnavailable : null,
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
                    ? 'Payment unavailable (preview only)'
                    : 'Loading Quote...',
                textAlign: TextAlign.center,
                style:
                    const TextStyle(fontWeight: FontWeight.w800, fontSize: 15),
              ),
            ),
          ],
        ),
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
      case 'SOL':
        return const Color(0xFF14F195);
      case 'BNB':
        return const Color(0xFFF3BA2F);
      case 'USDT':
        return const Color(0xFF26A17B);
      default:
        return const Color(0xFF00E5A0);
    }
  }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  RECEIPT VIEW: Post-payment receipt
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

class PosReceiptSheet extends StatelessWidget {
  final PosTransactionRecord tx;

  const PosReceiptSheet({super.key, required this.tx});

  String get _receiptText {
    final buf = StringBuffer();
    buf.writeln('═══ EQUINOX POS RECEIPT ═══');
    buf.writeln('Transaction: ${tx.id}');
    buf.writeln(
        'Date: ${tx.timestamp.day}/${tx.timestamp.month}/${tx.timestamp.year} ${tx.timestamp.hour.toString().padLeft(2, '0')}:${tx.timestamp.minute.toString().padLeft(2, '0')}');
    buf.writeln('Paid: ${tx.payAmount.toStringAsFixed(6)} ${tx.payCoin}');
    buf.writeln(
        'Merchant Receives: \$${tx.merchantUsdtAmount.toStringAsFixed(2)} USDT');
    buf.writeln('Fee: ${tx.feePct.toStringAsFixed(2)}%');
    buf.writeln('Provider: ${tx.provider}');
    if (tx.memo != null && tx.memo!.isNotEmpty) {
      buf.writeln('Memo: ${tx.memo}');
    }
    buf.writeln(
        'Merchant: ${tx.merchantAddress.length > 14 ? '${tx.merchantAddress.substring(0, 6)}...${tx.merchantAddress.substring(tx.merchantAddress.length - 4)}' : tx.merchantAddress}');
    buf.writeln('Status: ${tx.status.toUpperCase()}');
    buf.writeln('═══════════════════════════');
    return buf.toString();
  }

  @override
  Widget build(BuildContext context) {
    final shortAddr = tx.merchantAddress.length > 14
        ? '${tx.merchantAddress.substring(0, 6)}...${tx.merchantAddress.substring(tx.merchantAddress.length - 4)}'
        : tx.merchantAddress;

    return Container(
      padding: EdgeInsets.fromLTRB(
          20, 16, 20, MediaQuery.of(context).viewInsets.bottom + 24),
      decoration: const BoxDecoration(
        color: Color(0xFF090E1A),
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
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
            const SizedBox(height: 20),

            // Success icon
            Center(
              child: Container(
                width: 64,
                height: 64,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: LinearGradient(
                    colors: [
                      const Color(0xFF059669).withValues(alpha: 0.3),
                      const Color(0xFF10B981).withValues(alpha: 0.1),
                    ],
                  ),
                  border: Border.all(color: const Color(0xFF10B981), width: 2),
                ),
                child: const Icon(Icons.check_rounded,
                    color: Color(0xFF10B981), size: 32),
              ),
            ),
            const SizedBox(height: 14),
            const Center(
              child: Text('Payment Complete',
                  style: TextStyle(
                      color: Color(0xFF10B981),
                      fontSize: 20,
                      fontWeight: FontWeight.w800)),
            ),
            const SizedBox(height: 20),

            // Receipt card
            Container(
              padding: const EdgeInsets.all(16),
              decoration: BoxDecoration(
                color: const Color(0xFF13151C),
                borderRadius: BorderRadius.circular(16),
                border: Border.all(color: Colors.white.withValues(alpha: 0.06)),
              ),
              child: Column(
                children: [
                  _receiptRow('Transaction ID', tx.id),
                  const SizedBox(height: 10),
                  _receiptRow('Date & Time',
                      '${tx.timestamp.day}/${tx.timestamp.month}/${tx.timestamp.year}  ${tx.timestamp.hour.toString().padLeft(2, '0')}:${tx.timestamp.minute.toString().padLeft(2, '0')}:${tx.timestamp.second.toString().padLeft(2, '0')}'),
                  const Divider(height: 20, color: Colors.white12),
                  _receiptRow('You Paid',
                      '${tx.payAmount.toStringAsFixed(6)} ${tx.payCoin}'),
                  const SizedBox(height: 10),
                  _receiptRow('Merchant Receives',
                      '\$${tx.merchantUsdtAmount.toStringAsFixed(2)} USDT',
                      valueColor: const Color(0xFF10B981)),
                  const Divider(height: 20, color: Colors.white12),
                  _receiptRow('Platform Fee',
                      '${tx.feePct.toStringAsFixed(2)}%  (${tx.feeAmount.toStringAsFixed(6)} ${tx.payCoin})'),
                  const SizedBox(height: 10),
                  _receiptRow('Provider', tx.provider),
                  if (tx.memo != null && tx.memo!.isNotEmpty) ...[
                    const SizedBox(height: 10),
                    _receiptRow('Memo', tx.memo!),
                  ],
                  const SizedBox(height: 10),
                  _receiptRow('Merchant', shortAddr),
                  const Divider(height: 20, color: Colors.white12),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      const Text('Status',
                          style:
                              TextStyle(color: Colors.white54, fontSize: 12)),
                      Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 10, vertical: 4),
                        decoration: BoxDecoration(
                          color:
                              const Color(0xFF059669).withValues(alpha: 0.16),
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(Icons.check_circle_rounded,
                                color: Color(0xFF10B981), size: 14),
                            const SizedBox(width: 4),
                            Text(tx.status.toUpperCase(),
                                style: const TextStyle(
                                    color: Color(0xFF10B981),
                                    fontSize: 11,
                                    fontWeight: FontWeight.w700)),
                          ],
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),

            const SizedBox(height: 16),
            Row(
              children: [
                Expanded(
                  child: OutlinedButton.icon(
                    onPressed: () {
                      Clipboard.setData(ClipboardData(text: _receiptText));
                      HapticFeedback.lightImpact();
                      ScaffoldMessenger.of(context).showSnackBar(
                        const SnackBar(
                            content: Text('Receipt copied to clipboard')),
                      );
                    },
                    icon: const Icon(Icons.copy_rounded, size: 16),
                    label: const Text('Copy Receipt',
                        style: TextStyle(fontWeight: FontWeight.w700)),
                    style: OutlinedButton.styleFrom(
                      foregroundColor: const Color(0xFF00E5A0),
                      side: const BorderSide(color: Color(0xFF00E5A0)),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: ElevatedButton(
                    onPressed: () => Navigator.of(context).pop(),
                    style: ElevatedButton.styleFrom(
                      backgroundColor: const Color(0xFF00E5A0),
                      foregroundColor: const Color(0xFF08090C),
                      padding: const EdgeInsets.symmetric(vertical: 14),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                    child: const Text('Done',
                        style: TextStyle(
                            fontWeight: FontWeight.w800, fontSize: 15)),
                  ),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _receiptRow(String label, String value, {Color? valueColor}) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Flexible(
          flex: 2,
          child: Text(label,
              style: const TextStyle(color: Colors.white54, fontSize: 12)),
        ),
        const SizedBox(width: 10),
        Flexible(
          flex: 3,
          child: Text(value,
              textAlign: TextAlign.right,
              style: TextStyle(
                  color: valueColor ?? Colors.white,
                  fontSize: 12,
                  fontWeight: FontWeight.w600)),
        ),
      ],
    );
  }
}
