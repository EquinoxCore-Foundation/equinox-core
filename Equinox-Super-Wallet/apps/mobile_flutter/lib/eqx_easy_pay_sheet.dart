import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;
import 'eqx_i18n.dart';
import 'eqx_multichain_vault.dart';
import 'services/biometric_service.dart';
import 'services/equinox_rpc_service.dart';
import 'services/network_controller.dart';
import 'widgets/network_switcher_pill.dart';

class EqxEasyPaySheet extends StatefulWidget {
  const EqxEasyPaySheet({
    super.key,
    this.initialAsset,
    this.initialAmount,
    this.initialRecipient,
    this.initialNote,
    this.initialTab = 0,
    this.intentSourceLabel,
    this.httpClient,
  });

  final String? initialAsset;
  final String? initialAmount;
  final String? initialRecipient;
  final String? initialNote;
  final int initialTab;
  final String? intentSourceLabel;
  final http.Client? httpClient;

  @override
  State<EqxEasyPaySheet> createState() => _EqxEasyPaySheetState();
}

class _EqxEasyPaySheetState extends State<EqxEasyPaySheet> {
  int _tab = 0; // 0 = Send, 1 = Pay Link, 2 = Split Bill
  late String _asset;
  int _splitPeople = 2;
  int _lastNetworkEpoch = NetworkController.instance.cacheEpoch;

  bool _loadingLiveMeta = false;
  bool _sending = false;
  String? _senderAddress;
  String? _liveBalanceEqx;
  EquinoxFeeEstimate? _feeEstimate;
  String? _sendError;
  EquinoxSendResult? _lastSendResult;

  final TextEditingController _recipientCtrl = TextEditingController();
  final TextEditingController _amountCtrl =
      TextEditingController(text: '25.00');
  final TextEditingController _noteCtrl = TextEditingController();
  final TextEditingController _myHandleCtrl =
      TextEditingController(text: 'user@equinox');
  final TextEditingController _billTotalCtrl =
      TextEditingController(text: '100.00');

  double get _parsedAmount => double.tryParse(_amountCtrl.text.trim()) ?? 0.0;
  double get _parsedBill => double.tryParse(_billTotalCtrl.text.trim()) ?? 0.0;

  @override
  void initState() {
    super.initState();
    _tab = widget.initialTab.clamp(0, 2);
    _asset = _normalizeSupportedAsset(widget.initialAsset);
    if (widget.initialRecipient != null &&
        widget.initialRecipient!.trim().isNotEmpty) {
      _recipientCtrl.text = widget.initialRecipient!.trim();
    }
    if (widget.initialAmount != null &&
        widget.initialAmount!.trim().isNotEmpty) {
      _amountCtrl.text = widget.initialAmount!.trim();
    }
    if (widget.initialNote != null && widget.initialNote!.trim().isNotEmpty) {
      _noteCtrl.text = widget.initialNote!.trim();
    }
    NetworkController.instance.addListener(_onNetworkChanged);
    if (_isLiveTestnetSend &&
        NetworkController.instance.backgroundPollingEnabled) {
      unawaited(_loadLiveTestnetData());
    }
  }

  static String _normalizeSupportedAsset(String? raw) {
    final trimmed = (raw ?? '').trim();
    if (trimmed.isEmpty) return 'USDC';
    switch (trimmed.toUpperCase()) {
      case 'USDC':
      case 'TUSDC':
        return 'USDC';
      case 'USDT':
      case 'TUSDT':
        return 'USDT';
      case 'EQX':
      case 'TEQX':
        return NetworkController.instance.symbol;
      default:
        return NetworkController.instance.symbol;
    }
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _recipientCtrl.dispose();
    _amountCtrl.dispose();
    _noteCtrl.dispose();
    _myHandleCtrl.dispose();
    _billTotalCtrl.dispose();
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    final controller = NetworkController.instance;
    final epochChanged = controller.cacheEpoch != _lastNetworkEpoch;
    setState(() {
      if (_asset == 'EQX' || _asset == 'tEQX') {
        _asset = controller.symbol;
      }
      if (epochChanged) {
        _lastNetworkEpoch = controller.cacheEpoch;
        _senderAddress = null;
        _liveBalanceEqx = null;
        _feeEstimate = null;
        _sendError = null;
        _lastSendResult = null;
      }
    });
    if (_isLiveTestnetSend && controller.backgroundPollingEnabled) {
      unawaited(_loadLiveTestnetData());
    }
  }

  bool get _isEquinoxAsset => _asset == 'EQX' || _asset == 'tEQX';
  bool get _isLiveTestnetSend =>
      NetworkController.instance.isTestnet && _asset == 'tEQX';

  String? _recipientPrefixError() {
    final recipient = _recipientCtrl.text.trim();
    if (recipient.isEmpty) return null;
    if (_isEquinoxAsset &&
        (recipient.startsWith('@') || recipient.endsWith('.eqx'))) {
      return null;
    }
    final lower = recipient.toLowerCase();
    if (_isEquinoxAsset ||
        lower.startsWith('eqx') ||
        lower.startsWith('teqx')) {
      return NetworkController.instance.validateRecipientAddress(recipient);
    }
    return null;
  }

  Future<void> _loadLiveTestnetData() async {
    if (!_isLiveTestnetSend) return;
    final controller = NetworkController.instance;
    final config = controller.config;
    final requestEpoch = controller.cacheEpoch;
    if (!_loadingLiveMeta && mounted) {
      setState(() => _loadingLiveMeta = true);
    }
    try {
      String? senderAddr;
      String? liveBal;
      if (EqxMultiChainVault.isUnlocked) {
        final seed = await EqxMultiChainVault.requireUnlockedSeed();
        final addrs = await EqxMultiChainVault.deriveAddresses(
          seed,
          networkConfig: config,
        );
        senderAddr = addrs.eqxAddress;
        final bal = await EqxMultiChainVault.fetchEqxBalance(
          addrs,
          networkConfig: config,
          httpClient: widget.httpClient,
        );
        liveBal = bal.balance;
      }
      final rpc = EquinoxRpcService(
        networkConfig: config,
        httpClient: widget.httpClient,
      );
      final fee = await rpc.getFeeEstimate().catchError(
            (_) => EquinoxFeeEstimate(
              standardFeeAtomic: EquinoxRpcService.defaultMinFeeAtomic,
              fastFeeAtomic:
                  EquinoxRpcService.defaultMinFeeAtomic * BigInt.from(2),
              minRelayFeeAtomic: EquinoxRpcService.defaultMinFeeAtomic,
            ),
          );
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _senderAddress = senderAddr ?? _senderAddress;
        _liveBalanceEqx = liveBal ?? _liveBalanceEqx;
        _feeEstimate = fee;
      });
    } catch (_) {
      // Keep default fee estimate display if node cannot be reached.
    } finally {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _loadingLiveMeta = false);
      }
    }
  }

  Future<void> _submitLiveTestnetSend() async {
    final recipient = _recipientCtrl.text.trim();
    if (recipient.isEmpty) {
      _toast(EqxI18n.t('invalid_rec'), isError: true);
      return;
    }
    final guardError = _recipientPrefixError();
    if (guardError != null) {
      _toast(guardError, isError: true);
      return;
    }
    final BigInt amountAtomic;
    try {
      amountAtomic = EquinoxRpcService.parseDecimalEqxToAtomic(_amountCtrl.text);
    } on FormatException catch (e) {
      _toast(e.message, isError: true);
      return;
    }

    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    setState(() {
      _sending = true;
      _sendError = null;
      _lastSendResult = null;
    });
    try {
      final rpc = EquinoxRpcService(
        networkConfig: config,
        httpClient: widget.httpClient,
      );
      // Security: resolve @name.eqx handle and live fee BEFORE prompting biometric approval
      // so the user authorizes the verified destination address and actual fee.
      final trimmedRec = recipient.trim();
      final resolvedRecipient =
          (trimmedRec.startsWith('@') || trimmedRec.endsWith('.eqx'))
              ? await rpc.resolveNameAddress(trimmedRec)
              : trimmedRec;
      final feeToUse = _feeEstimate?.standardFeeAtomic ??
          (await rpc.getFeeEstimate()).standardFeeAtomic;
      if (!await BiometricService.authenticateIfEnabled(
        reason:
            'Authenticate to send ${EquinoxRpcService.formatSmallOrFeeAmount(amountAtomic, isTestnet: config.isTestnet, coinSymbol: config.symbol)} to $resolvedRecipient (fee ${EquinoxRpcService.formatDualEqxEqi(feeToUse, isTestnet: config.isTestnet, coinSymbol: config.symbol)}).',
      )) {
        throw StateError('Transaction signing was not authorized.');
      }
      final result = await rpc.sendEquinoxTransfer(
        recipientAddressOrHandle: resolvedRecipient,
        amountAtomic: amountAtomic,
        feeAtomicOverride: feeToUse,
      );
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _lastSendResult = result;
        _sendError = null;
      });
      NetworkController.instance.notifyBalanceUpdated();
      _toast(
        'Sent ${EquinoxRpcService.formatSmallOrFeeAmount(result.sentAtomic, isTestnet: config.isTestnet, coinSymbol: config.symbol)} • TXID ${result.txid}',
      );
      if (NetworkController.instance.backgroundPollingEnabled) {
        unawaited(_loadLiveTestnetData());
      }
    } catch (e) {
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      final msg = e.toString().replaceFirst(RegExp(r'^Bad state:\s*'), '');
      setState(() => _sendError = msg);
      _toast(msg, isError: true);
    } finally {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _sending = false);
      }
    }
  }

  void _toast(String msg, {bool isError = false}) {
    HapticFeedback.mediumImpact();
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(msg),
        backgroundColor: isError ? Colors.redAccent : const Color(0xFF059669),
      ),
    );
  }

  String _buildPayLink(double amount, String note) {
    final safeNote = Uri.encodeComponent(note.trim());
    if (_isLiveTestnetSend &&
        _senderAddress != null &&
        _senderAddress!.isNotEmpty) {
      final chain = NetworkController.instance.chainId;
      final amtStr = amount.toStringAsFixed(8);
      return 'equinox:$_senderAddress?amount=$amtStr&chain=$chain${safeNote.isNotEmpty ? '&memo=$safeNote' : ''}';
    }
    final handle = _myHandleCtrl.text.trim().isEmpty
        ? 'user@equinox'
        : _myHandleCtrl.text.trim();
    return 'https://pay.equinox.app/$handle?asset=$_asset&amt=${amount.toStringAsFixed(2)}&note=$safeNote';
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<String>(
      valueListenable: EqxI18n.localeNotifier,
      builder: (context, lang, _) {
        return Directionality(
          textDirection: EqxI18n.isRtl ? TextDirection.rtl : TextDirection.ltr,
          child: Container(
            padding: EdgeInsets.fromLTRB(
              18,
              14,
              18,
              MediaQuery.of(context).viewInsets.bottom + 20,
            ),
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
                        borderRadius: BorderRadius.circular(10),
                      ),
                    ),
                  ),
                  const SizedBox(height: 14),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              EqxI18n.t('title'),
                              style: const TextStyle(
                                color: Colors.white,
                                fontSize: 18,
                                fontWeight: FontWeight.bold,
                              ),
                            ),
                            Text(
                              _isLiveTestnetSend
                                  ? 'Live Testnet tEQX • Sign & Broadcast on Chain ${NetworkController.instance.chainId}'
                                  : EqxI18n.t('subtitle'),
                              style: const TextStyle(
                                  color: Color(0xFF00E5A0), fontSize: 11),
                            ),
                          ],
                        ),
                      ),
                      Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 10, vertical: 2),
                        decoration: BoxDecoration(
                          color: const Color(0xFF141D30),
                          borderRadius: BorderRadius.circular(12),
                          border: Border.all(color: const Color(0xFF23304A)),
                        ),
                        child: DropdownButton<String>(
                          value: lang,
                          dropdownColor: const Color(0xFF141D30),
                          underline: const SizedBox.shrink(),
                          icon: const Icon(Icons.language,
                              color: Color(0xFF00E5A0), size: 16),
                          style: const TextStyle(
                              color: Colors.white,
                              fontSize: 12,
                              fontWeight: FontWeight.w600),
                          items: EqxI18n.supportedLanguages.entries
                              .map((e) => DropdownMenuItem(
                                  value: e.key, child: Text(e.value)))
                              .toList(),
                          onChanged: (v) {
                            if (v != null) EqxI18n.setLanguage(v);
                          },
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  // Asset Selector (Default Stablecoin USDC / USDT / EQX or tEQX)
                  const TestnetModeBanner(),
                  if (NetworkController.instance.isTestnet)
                    const SizedBox(height: 10),
                  if (widget.intentSourceLabel != null &&
                      widget.intentSourceLabel!.trim().isNotEmpty) ...[
                    Container(
                      key: const ValueKey('easy-pay-intent-banner'),
                      padding: const EdgeInsets.symmetric(
                        horizontal: 10,
                        vertical: 7,
                      ),
                      decoration: BoxDecoration(
                        color: const Color(0xFF38BDF8).withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(
                          color:
                              const Color(0xFF38BDF8).withValues(alpha: 0.45),
                        ),
                      ),
                      child: Row(
                        children: [
                          const Icon(
                            Icons.auto_awesome_rounded,
                            color: Color(0xFF38BDF8),
                            size: 14,
                          ),
                          const SizedBox(width: 7),
                          Expanded(
                            child: Text(
                              'Prefilled via ${widget.intentSourceLabel}',
                              style: const TextStyle(
                                color: Color(0xFFE0F2FE),
                                fontSize: 11,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 10),
                  ],
                  Row(
                    children: [
                      'USDC',
                      'USDT',
                      NetworkController.instance.symbol,
                    ].map((sym) {
                      final active = _asset == sym;
                      return Expanded(
                        child: GestureDetector(
                          onTap: () {
                            setState(() {
                              _asset = sym;
                              _sendError = null;
                              _lastSendResult = null;
                            });
                            if (_isLiveTestnetSend &&
                                NetworkController
                                    .instance.backgroundPollingEnabled) {
                              unawaited(_loadLiveTestnetData());
                            }
                          },
                          child: Container(
                            margin: const EdgeInsets.symmetric(horizontal: 4),
                            padding: const EdgeInsets.symmetric(vertical: 8),
                            decoration: BoxDecoration(
                              color: active
                                  ? const Color(0xFF00E5A0)
                                      .withValues(alpha: 0.16)
                                  : const Color(0xFF111827),
                              borderRadius: BorderRadius.circular(10),
                              border: Border.all(
                                color: active
                                    ? const Color(0xFF00E5A0)
                                    : const Color(0xFF1F2937),
                              ),
                            ),
                            alignment: Alignment.center,
                            child: Text(
                              sym,
                              style: TextStyle(
                                color: active
                                    ? const Color(0xFF00E5A0)
                                    : Colors.white60,
                                fontWeight: FontWeight.bold,
                                fontSize: 12,
                              ),
                            ),
                          ),
                        ),
                      );
                    }).toList(),
                  ),
                  const SizedBox(height: 12),
                  // Mode Tabs
                  Container(
                    padding: const EdgeInsets.all(4),
                    decoration: BoxDecoration(
                      color: const Color(0xFF111827),
                      borderRadius: BorderRadius.circular(12),
                    ),
                    child: Row(
                      children: [
                        _tabBtn(0, EqxI18n.t('tab_send')),
                        _tabBtn(1, EqxI18n.t('tab_link')),
                        _tabBtn(2, EqxI18n.t('tab_split')),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                  if (_tab == 0) _buildSendView(),
                  if (_tab == 1) _buildLinkView(),
                  if (_tab == 2) _buildSplitView(),
                ],
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _tabBtn(int idx, String label) {
    final active = _tab == idx;
    return Expanded(
      child: GestureDetector(
        onTap: () => setState(() => _tab = idx),
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 10),
          decoration: BoxDecoration(
            color: active ? const Color(0xFF00E5A0) : Colors.transparent,
            borderRadius: BorderRadius.circular(9),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            style: TextStyle(
              color: active ? const Color(0xFF090E1A) : Colors.white60,
              fontWeight: FontWeight.bold,
              fontSize: 12,
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildSendView() {
    final hasRecipient = _recipientCtrl.text.trim().isNotEmpty;
    final prefixError = _recipientPrefixError();
    final netConfig = NetworkController.instance.config;
    final liveTestnet = _isLiveTestnetSend;
    final feeAtomic =
        _feeEstimate?.standardFeeAtomic ?? EquinoxRpcService.defaultMinFeeAtomic;
    final feeDualDisplay = EquinoxRpcService.formatDualEqxEqi(
      feeAtomic,
      isTestnet: netConfig.isTestnet,
      coinSymbol: netConfig.symbol,
    );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (liveTestnet) ...[
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
            margin: const EdgeInsets.only(bottom: 10),
            decoration: BoxDecoration(
              color: const Color(0xFF111827),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                color: NetworkColors.testnetCyberCyan.withValues(alpha: 0.35),
              ),
            ),
            child: Wrap(
              alignment: WrapAlignment.spaceBetween,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 8,
              runSpacing: 4,
              children: [
                Text(
                  'Available ${netConfig.symbol}',
                  style: const TextStyle(color: Colors.white70, fontSize: 11.5),
                ),
                Text(
                  _loadingLiveMeta && _liveBalanceEqx == null
                      ? 'Syncing...'
                      : '${_liveBalanceEqx ?? '—'} ${netConfig.symbol}',
                  style: const TextStyle(
                    color: NetworkColors.testnetCyberCyan,
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                    fontFamily: 'monospace',
                  ),
                ),
              ],
            ),
          ),
        ],
        TextField(
          key: const ValueKey('easy-pay-recipient-input'),
          controller: _recipientCtrl,
          onChanged: (_) => setState(() {}),
          style: const TextStyle(color: Colors.white, fontSize: 14),
          decoration: _inputDec(
            _isEquinoxAsset
                ? 'Recipient ${netConfig.name} address (${netConfig.addressPrefix}..., E..., or @name.eqx)'
                : EqxI18n.t('recipient_hint'),
            Icons.alternate_email,
          ),
        ),
        if (prefixError != null) ...[
          const SizedBox(height: 8),
          Container(
            key: const ValueKey('easy-pay-prefix-error'),
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: const Color(0xFFEF4444).withValues(alpha: 0.14),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                color: const Color(0xFFEF4444).withValues(alpha: 0.6),
              ),
            ),
            child: Row(
              children: [
                const Icon(Icons.error_outline_rounded,
                    color: Color(0xFFFCA5A5), size: 18),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    prefixError,
                    style: const TextStyle(
                      color: Color(0xFFFCA5A5),
                      fontSize: 11,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ] else if (hasRecipient && !liveTestnet) ...[
          const SizedBox(height: 8),
          Container(
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: const Color(0xFFF59E0B).withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                  color: const Color(0xFFF59E0B).withValues(alpha: 0.4)),
            ),
            child: Row(
              children: [
                const Icon(Icons.warning_amber_rounded,
                    color: Color(0xFFF59E0B), size: 18),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    EqxI18n.t('new_recipient_warn'),
                    style:
                        const TextStyle(color: Color(0xFFFCD34D), fontSize: 11),
                  ),
                ),
              ],
            ),
          ),
        ],
        const SizedBox(height: 10),
        TextField(
          key: const ValueKey('easy-pay-amount-input'),
          controller: _amountCtrl,
          keyboardType: const TextInputType.numberWithOptions(decimal: true),
          onChanged: (_) => setState(() {}),
          style: const TextStyle(
              color: Colors.white, fontSize: 18, fontWeight: FontWeight.bold),
          decoration: _inputDec('${EqxI18n.t('amount_label')} ($_asset)',
              Icons.payments_outlined),
        ),
        const SizedBox(height: 10),
        if (liveTestnet)
          Container(
            key: const ValueKey('easy-pay-live-fee-box'),
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: const Color(0xFF00E5A0).withValues(alpha: 0.08),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                  color: const Color(0xFF00E5A0).withValues(alpha: 0.35)),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  width: double.infinity,
                  child: Wrap(
                    alignment: WrapAlignment.spaceBetween,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 8,
                    runSpacing: 4,
                    children: [
                      const Text(
                        'Estimated Network Fee',
                        style: TextStyle(
                          color: Color(0xFFA7F3D0),
                          fontSize: 11.5,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Text(
                        feeDualDisplay,
                        style: const TextStyle(
                          color: Color(0xFF00E5A0),
                          fontSize: 11.5,
                          fontWeight: FontWeight.w700,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'Signed locally with vault Ed25519 key (v2 UTXO + change) and broadcast to ${netConfig.rpcUrl}',
                  style: const TextStyle(color: Colors.white60, fontSize: 10.5),
                ),
              ],
            ),
          )
        else
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: const Color(0xFFF59E0B).withValues(alpha: 0.1),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(
                  color: const Color(0xFFF59E0B).withValues(alpha: 0.4)),
            ),
            child: Text(
              EqxI18n.t('fee_unavailable'),
              style: const TextStyle(color: Color(0xFFFCD34D), fontSize: 12),
            ),
          ),
        if (_sendError != null) ...[
          const SizedBox(height: 8),
          Container(
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: const Color(0xFF3B1219),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: Colors.redAccent),
            ),
            child: Text(
              _sendError!,
              style: const TextStyle(color: Color(0xFFFCA5A5), fontSize: 11.5),
            ),
          ),
        ],
        if (_lastSendResult != null) ...[
          const SizedBox(height: 8),
          Container(
            key: const ValueKey('easy-pay-send-confirmation'),
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: const Color(0xFF052E24),
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: const Color(0xFF00E5A0)),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Broadcast Confirmed (${_lastSendResult!.status})',
                  style: const TextStyle(
                    color: Color(0xFF00E5A0),
                    fontSize: 12,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                const SizedBox(height: 4),
                SelectableText(
                  'TXID: ${_lastSendResult!.txid}',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 11,
                    fontFamily: 'monospace',
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  'Fee: ${EquinoxRpcService.formatDualEqxEqi(_lastSendResult!.feeAtomic, isTestnet: netConfig.isTestnet, coinSymbol: netConfig.symbol)} • Change: ${EquinoxRpcService.formatSmallOrFeeAmount(_lastSendResult!.changeAtomic, isTestnet: netConfig.isTestnet, coinSymbol: netConfig.symbol)}',
                  style: const TextStyle(color: Colors.white70, fontSize: 10.5),
                ),
              ],
            ),
          ),
        ],
        const SizedBox(height: 8),
        ElevatedButton(
          key: const ValueKey('easy-pay-submit-btn'),
          onPressed: _sending
              ? null
              : () {
                  if (liveTestnet) {
                    unawaited(_submitLiveTestnetSend());
                    return;
                  }
                  if (_recipientCtrl.text.trim().isEmpty) {
                    _toast(EqxI18n.t('invalid_rec'), isError: true);
                    return;
                  }
                  final guardError = _recipientPrefixError();
                  if (guardError != null) {
                    _toast(guardError, isError: true);
                    return;
                  }
                  if (_parsedAmount <= 0) {
                    _toast(EqxI18n.t('invalid_amt'), isError: true);
                    return;
                  }
                  _toast(EqxI18n.t('send_done'), isError: true);
                },
          style: ElevatedButton.styleFrom(
            backgroundColor: const Color(0xFF00E5A0),
            foregroundColor: const Color(0xFF090E1A),
            padding: const EdgeInsets.symmetric(vertical: 15),
            shape:
                RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
          ),
          child: Text(
            liveTestnet
                ? (_sending
                    ? 'Signing & Broadcasting...'
                    : 'Send ${netConfig.symbol}')
                : EqxI18n.t('send_btn'),
            style: const TextStyle(fontSize: 15, fontWeight: FontWeight.bold),
          ),
        ),
      ],
    );
  }

  Widget _buildLinkView() {
    final link = _buildPayLink(_parsedAmount, _noteCtrl.text);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _myHandleCtrl,
          onChanged: (_) => setState(() {}),
          style: const TextStyle(color: Colors.white),
          decoration: _inputDec(EqxI18n.t('your_handle'), Icons.person_outline),
        ),
        const SizedBox(height: 10),
        TextField(
          controller: _amountCtrl,
          keyboardType: const TextInputType.numberWithOptions(decimal: true),
          onChanged: (_) => setState(() {}),
          style:
              const TextStyle(color: Colors.white, fontWeight: FontWeight.bold),
          decoration: _inputDec(
              '${EqxI18n.t('amount_label')} ($_asset)', Icons.attach_money),
        ),
        const SizedBox(height: 10),
        TextField(
          controller: _noteCtrl,
          onChanged: (_) => setState(() {}),
          style: const TextStyle(color: Colors.white),
          decoration: _inputDec(EqxI18n.t('note_hint'), Icons.edit_note),
        ),
        const SizedBox(height: 12),
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: const Color(0xFF111827),
            borderRadius: BorderRadius.circular(12),
            border: Border.all(
                color: const Color(0xFF00E5A0).withValues(alpha: 0.4)),
          ),
          child: SelectableText(
            link,
            style: const TextStyle(color: Color(0xFF38BDF8), fontSize: 12),
          ),
        ),
        const SizedBox(height: 8),
        Text(
          _isLiveTestnetSend
              ? 'Live Equinox Testnet request URI (Chain ${NetworkController.instance.chainId})'
              : EqxI18n.t('link_preview_notice'),
          style: TextStyle(
            color: _isLiveTestnetSend
                ? const Color(0xFF00E5A0)
                : const Color(0xFFF59E0B),
            fontSize: 11,
          ),
        ),
        const SizedBox(height: 14),
        ElevatedButton.icon(
          onPressed: () {
            Clipboard.setData(ClipboardData(text: link));
            _toast(_isLiveTestnetSend
                ? 'Live $_asset payment request link copied.'
                : EqxI18n.t('link_copied'));
          },
          icon: const Icon(Icons.copy, size: 18),
          label: Text(EqxI18n.t('gen_link_btn'),
              style: const TextStyle(fontWeight: FontWeight.bold)),
          style: ElevatedButton.styleFrom(
            backgroundColor: const Color(0xFF00E5A0),
            foregroundColor: const Color(0xFF090E1A),
            padding: const EdgeInsets.symmetric(vertical: 14),
            shape:
                RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
          ),
        ),
      ],
    );
  }

  Widget _buildSplitView() {
    final share = _splitPeople > 0 ? (_parsedBill / _splitPeople) : 0.0;
    final formattedShare = _isLiveTestnetSend
        ? share.toStringAsFixed(8)
        : share.toStringAsFixed(2);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _billTotalCtrl,
          keyboardType: const TextInputType.numberWithOptions(decimal: true),
          onChanged: (_) => setState(() {}),
          style: const TextStyle(
              color: Colors.white, fontSize: 18, fontWeight: FontWeight.bold),
          decoration: _inputDec(
              '${EqxI18n.t('total_bill')} ($_asset)', Icons.receipt_long),
        ),
        const SizedBox(height: 12),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Text(
              '${EqxI18n.t('people_count')}: $_splitPeople',
              style: const TextStyle(
                  color: Colors.white, fontWeight: FontWeight.w600),
            ),
            Row(
              children: [
                IconButton(
                  onPressed: _splitPeople > 2
                      ? () => setState(() => _splitPeople--)
                      : null,
                  icon: const Icon(Icons.remove_circle_outline,
                      color: Colors.white70),
                ),
                IconButton(
                  onPressed: _splitPeople < 20
                      ? () => setState(() => _splitPeople++)
                      : null,
                  icon: const Icon(Icons.add_circle_outline,
                      color: Color(0xFF00E5A0)),
                ),
              ],
            ),
          ],
        ),
        Container(
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(
            color: const Color(0xFF111827),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: const Color(0xFF1F2937)),
          ),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(EqxI18n.t('per_person'),
                  style: const TextStyle(color: Colors.white70)),
              Text(
                '$formattedShare $_asset',
                style: const TextStyle(
                    color: Color(0xFF00E5A0),
                    fontSize: 20,
                    fontWeight: FontWeight.bold),
              ),
            ],
          ),
        ),
        const SizedBox(height: 8),
        Text(
          _isLiveTestnetSend
              ? 'Live Equinox Testnet split request (Chain ${NetworkController.instance.chainId})'
              : EqxI18n.t('link_preview_notice'),
          style: TextStyle(
            color: _isLiveTestnetSend
                ? const Color(0xFF00E5A0)
                : const Color(0xFFF59E0B),
            fontSize: 11,
          ),
        ),
        const SizedBox(height: 14),
        ElevatedButton.icon(
          onPressed: () {
            if (_parsedBill <= 0) {
              _toast(EqxI18n.t('invalid_amt'), isError: true);
              return;
            }
            final splitLink =
                _buildPayLink(share, 'Split Bill ($_splitPeople people)');
            final msg =
                'Split Bill: $formattedShare $_asset each -> $splitLink';
            Clipboard.setData(ClipboardData(text: msg));
            _toast(_isLiveTestnetSend
                ? 'Live $_asset split request copied.'
                : EqxI18n.t('split_copied'));
          },
          icon: const Icon(Icons.call_split, size: 18),
          label: Text(EqxI18n.t('copy_split'),
              style: const TextStyle(fontWeight: FontWeight.bold)),
          style: ElevatedButton.styleFrom(
            backgroundColor: const Color(0xFF00E5A0),
            foregroundColor: const Color(0xFF090E1A),
            padding: const EdgeInsets.symmetric(vertical: 14),
            shape:
                RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
          ),
        ),
        if (_isLiveTestnetSend) ...[
          const SizedBox(height: 8),
          OutlinedButton.icon(
            key: const ValueKey('easy-pay-split-send-btn'),
            onPressed: () {
              if (_parsedBill <= 0) {
                _toast(EqxI18n.t('invalid_amt'), isError: true);
                return;
              }
              setState(() {
                _amountCtrl.text = formattedShare;
                _tab = 0;
              });
            },
            icon: const Icon(Icons.send_rounded, size: 16),
            label: Text('Pay Share Now ($formattedShare $_asset)'),
            style: OutlinedButton.styleFrom(
              foregroundColor: const Color(0xFF00E5A0),
              side: const BorderSide(color: Color(0xFF00E5A0)),
              padding: const EdgeInsets.symmetric(vertical: 13),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(14),
              ),
            ),
          ),
        ],
      ],
    );
  }

  InputDecoration _inputDec(String hint, IconData icon) {
    return InputDecoration(
      prefixIcon: Icon(icon, color: Colors.white54, size: 18),
      hintText: hint,
      hintStyle: const TextStyle(color: Colors.white38, fontSize: 12),
      filled: true,
      fillColor: const Color(0xFF111827),
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(12),
        borderSide: const BorderSide(color: Color(0xFF1F2937)),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(12),
        borderSide: const BorderSide(color: Color(0xFF1F2937)),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(12),
        borderSide: const BorderSide(color: Color(0xFF00E5A0)),
      ),
    );
  }
}
