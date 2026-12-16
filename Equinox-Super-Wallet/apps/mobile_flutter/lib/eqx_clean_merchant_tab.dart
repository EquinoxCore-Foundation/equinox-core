import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'eqx_multichain_vault.dart';
import 'services/network_controller.dart';

class EqxCleanMerchantTab extends StatefulWidget {
  const EqxCleanMerchantTab({super.key, this.initialChain});

  final String? initialChain;

  @override
  State<EqxCleanMerchantTab> createState() => _EqxCleanMerchantTabState();
}

class _EqxCleanMerchantTabState extends State<EqxCleanMerchantTab> {
  static const List<String> _supportedChains = [
    'EQX',
    'BTC',
    'ETH',
    'ARB',
    'SOL',
    'TON',
    'USDT',
    'USDC',
  ];

  late String _selectedChain;
  MultiChainAddresses? _addrs;
  String? _verificationError;
  bool _checking = false;
  int _lastNetworkEpoch = NetworkController.instance.cacheEpoch;

  final TextEditingController _amountCtrl = TextEditingController();
  final TextEditingController _memoCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    final initial = widget.initialChain?.trim().toUpperCase();
    _selectedChain = (initial != null && _supportedChains.contains(initial))
        ? initial
        : 'EQX';
    NetworkController.instance.addListener(_onNetworkChanged);
    _initAddresses();
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _amountCtrl.dispose();
    _memoCtrl.dispose();
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    final controller = NetworkController.instance;
    if (controller.cacheEpoch == _lastNetworkEpoch) {
      setState(() {});
      return;
    }
    _lastNetworkEpoch = controller.cacheEpoch;
    setState(() {
      _addrs = null;
      _verificationError = null;
    });
    _initAddresses();
  }

  Future<void> _initAddresses() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() {
          _addrs = addrs;
          _verificationError = null;
        });
      }
    } catch (error) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() {
          _addrs = null;
          _verificationError =
              'Deposit address blocked: cryptographic verification failed ($error).';
        });
      }
    }
  }

  String get _activeAddress {
    if (_addrs == null || _verificationError != null) return '';
    if (_selectedChain == 'EQX') return _addrs!.eqxAddress;
    if (_selectedChain == 'BTC') return _addrs!.bitcoinAddress;
    if (_selectedChain == 'SOL') return _addrs!.solanaAddress;
    if (_selectedChain == 'TON') return _addrs!.tonAddress;
    return _addrs!.evmAddress;
  }

  String get _activePublicKeyHex {
    if (_addrs == null || _verificationError != null) return '';
    if (_selectedChain == 'EQX') return _addrs!.eqxPublicKeyHex;
    if (_selectedChain == 'BTC') return _addrs!.bitcoinPublicKeyHex;
    if (_selectedChain == 'SOL') return _addrs!.solanaPublicKeyHex;
    if (_selectedChain == 'TON') return _addrs!.tonPublicKeyHex;
    return _addrs!.evmPublicKeyHex;
  }

  String get _paymentUri {
    final addr = _activeAddress;
    if (addr.isEmpty) return '';
    final config = NetworkController.instance.config;
    final amt = _amountCtrl.text.trim();
    final memo = Uri.encodeComponent(_memoCtrl.text.trim());
    if (_selectedChain == 'EQX') {
      return amt.isEmpty
          ? 'equinox:$addr?chain=${config.chainId}'
          : 'equinox:$addr?amount=$amt&chain=${config.chainId}${memo.isNotEmpty ? '&memo=$memo' : ''}';
    }
    if (_selectedChain == 'BTC') {
      return amt.isEmpty
          ? 'bitcoin:$addr'
          : 'bitcoin:$addr?amount=$amt${memo.isNotEmpty ? '&message=$memo' : ''}';
    }
    if (_selectedChain == 'SOL') {
      return amt.isEmpty
          ? 'solana:$addr'
          : 'solana:$addr?amount=$amt${memo.isNotEmpty ? '&memo=$memo' : ''}';
    }
    if (_selectedChain == 'TON') {
      return amt.isEmpty
          ? 'ton://transfer/$addr'
          : 'ton://transfer/$addr?amount=$amt${memo.isNotEmpty ? '&text=$memo' : ''}';
    }
    return 'ethereum:$addr';
  }

  Future<void> _checkOnChainPayment() async {
    if (_addrs == null) return;
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    setState(() => _checking = true);
    try {
      final list = await EqxMultiChainVault.fetchAllBalances(
        _addrs!,
        networkConfig: config,
      );
      final match = _selectedChain == 'EQX'
          ? list
              .where((b) => b.symbol == config.symbol || b.symbol == 'EQX')
              .firstOrNull
          : list.where((b) => b.symbol == _selectedChain).firstOrNull;
      final balance = match?.balance;
      final displaySymbol =
          _selectedChain == 'EQX' ? config.symbol : _selectedChain;
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _checking = false);
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            behavior: SnackBarBehavior.floating,
            content: Text(
              balance == null
                  ? 'No $displaySymbol balance data available. This does not verify an invoice payment.'
                  : 'Balance observed: $balance $displaySymbol. This does not verify an invoice payment.',
            ),
            backgroundColor: const Color(0xFF1F2430),
          ),
        );
      }
    } catch (_) {
      if (mounted && requestEpoch == NetworkController.instance.cacheEpoch) {
        setState(() => _checking = false);
        ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(
            behavior: SnackBarBehavior.floating,
            content: Text(
                'Unable to load balance. No invoice payment was verified.'),
          ),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 36),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Minimal Network Pills
              Wrap(
                alignment: WrapAlignment.center,
                spacing: 6,
                runSpacing: 6,
                children: _supportedChains.map((sym) {
                  final active = _selectedChain == sym;
                  return ChoiceChip(
                    label: Text(
                      sym,
                      style: TextStyle(
                        color:
                            active ? const Color(0xFF08090C) : Colors.white70,
                        fontWeight: FontWeight.w700,
                        fontSize: 12,
                      ),
                    ),
                    selected: active,
                    showCheckmark: false,
                    selectedColor: Colors.white,
                    backgroundColor: const Color(0xFF13151C),
                    side: BorderSide(
                        color: Colors.white.withValues(alpha: 0.08)),
                    shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(20)),
                    onSelected: (_) => setState(() => _selectedChain = sym),
                  );
                }).toList(),
              ),
              const SizedBox(height: 20),

              // Floating Clean QR Card
              Container(
                padding: const EdgeInsets.all(24),
                decoration: BoxDecoration(
                  color: const Color(0xFF13151C),
                  borderRadius: BorderRadius.circular(28),
                  border:
                      Border.all(color: Colors.white.withValues(alpha: 0.06)),
                ),
                child: Column(
                  children: [
                    if (_verificationError != null)
                      Container(
                        padding: const EdgeInsets.all(16),
                        decoration: BoxDecoration(
                          color: const Color(0xFF3B1219),
                          borderRadius: BorderRadius.circular(16),
                          border: Border.all(color: Colors.redAccent),
                        ),
                        child: Column(
                          children: [
                            const Icon(Icons.gpp_bad_outlined,
                                color: Colors.redAccent, size: 36),
                            const SizedBox(height: 10),
                            Text(
                              _verificationError!,
                              textAlign: TextAlign.center,
                              style: const TextStyle(
                                color: Colors.redAccent,
                                fontSize: 12.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ],
                        ),
                      )
                    else ...[
                      Container(
                        padding: const EdgeInsets.all(14),
                        decoration: BoxDecoration(
                          color: Colors.white,
                          borderRadius: BorderRadius.circular(20),
                        ),
                        child: _paymentUri.isEmpty
                            ? const SizedBox(
                                width: 210,
                                height: 210,
                                child: Center(
                                  child: CircularProgressIndicator(),
                                ),
                              )
                            : Stack(
                                alignment: Alignment.center,
                                children: [
                                  QrImageView(
                                    data: _paymentUri,
                                    version: QrVersions.auto,
                                    size: 210,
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
                                      gradient: const LinearGradient(colors: [
                                        Color(0xFFF5B731),
                                        Color(0xFF00D68F)
                                      ]),
                                      border: Border.all(
                                          color: Colors.white, width: 3.5),
                                    ),
                                    alignment: Alignment.center,
                                    child: Text(
                                      _selectedChain,
                                      style: const TextStyle(
                                          color: Color(0xFF08090C),
                                          fontWeight: FontWeight.w900,
                                          fontSize: 10),
                                    ),
                                  ),
                                ],
                              ),
                      ),
                    ],
                    const SizedBox(height: 18),
                    Text(
                      'Receive $_selectedChain',
                      style: const TextStyle(
                          color: Colors.white,
                          fontSize: 16,
                          fontWeight: FontWeight.w700),
                    ),
                    const SizedBox(height: 8),
                    InkWell(
                      onTap: _activeAddress.isEmpty
                          ? null
                          : () {
                              Clipboard.setData(
                                  ClipboardData(text: _activeAddress));
                              HapticFeedback.lightImpact();
                              ScaffoldMessenger.of(context).showSnackBar(
                                SnackBar(
                                  behavior: SnackBarBehavior.floating,
                                  content: Text(
                                      '$_selectedChain address copied',
                                      style: const TextStyle(
                                          color: Colors.white,
                                          fontWeight: FontWeight.w600)),
                                  backgroundColor: const Color(0xFF1F2430),
                                ),
                              );
                            },
                      borderRadius: BorderRadius.circular(14),
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 14, vertical: 10),
                        decoration: BoxDecoration(
                          color: const Color(0xFF08090C),
                          borderRadius: BorderRadius.circular(14),
                        ),
                        child: Row(
                          children: [
                            Expanded(
                              child: Text(
                                _verificationError != null
                                    ? 'Address blocked — verification failed'
                                    : (_activeAddress.isEmpty
                                        ? 'Generating...'
                                        : _activeAddress),
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                    color: _verificationError != null
                                        ? Colors.redAccent
                                        : const Color(0xFF9CA3AF),
                                    fontSize: 12,
                                    fontFamily: 'monospace'),
                              ),
                            ),
                            if (_activeAddress.isNotEmpty) ...[
                              const SizedBox(width: 8),
                              const Icon(Icons.copy_rounded,
                                  size: 15, color: Colors.white70),
                            ],
                          ],
                        ),
                      ),
                    ),
                    if (_activePublicKeyHex.isNotEmpty) ...[
                      const SizedBox(height: 8),
                      Text(
                        'PubKey: ${_activePublicKeyHex.length > 20 ? '${_activePublicKeyHex.substring(0, 10)}...${_activePublicKeyHex.substring(_activePublicKeyHex.length - 8)}' : _activePublicKeyHex}',
                        style: const TextStyle(
                          color: Color(0xFF6B7280),
                          fontSize: 10.5,
                          fontFamily: 'monospace',
                        ),
                      ),
                    ],
                    const SizedBox(height: 14),
                    Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: _amountCtrl,
                            keyboardType: const TextInputType.numberWithOptions(
                                decimal: true),
                            onChanged: (_) => setState(() {}),
                            style: const TextStyle(
                                color: Colors.white, fontSize: 13),
                            decoration: InputDecoration(
                              hintText: 'Amount (optional)',
                              hintStyle: const TextStyle(
                                  color: Color(0xFF6B7280), fontSize: 12),
                              filled: true,
                              fillColor: const Color(0xFF08090C),
                              contentPadding: const EdgeInsets.symmetric(
                                  horizontal: 12, vertical: 12),
                              border: OutlineInputBorder(
                                  borderRadius: BorderRadius.circular(12),
                                  borderSide: BorderSide.none),
                            ),
                          ),
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: TextField(
                            controller: _memoCtrl,
                            onChanged: (_) => setState(() {}),
                            style: const TextStyle(
                                color: Colors.white, fontSize: 13),
                            decoration: InputDecoration(
                              hintText: 'Note (optional)',
                              hintStyle: const TextStyle(
                                  color: Color(0xFF6B7280), fontSize: 12),
                              filled: true,
                              fillColor: const Color(0xFF08090C),
                              contentPadding: const EdgeInsets.symmetric(
                                  horizontal: 12, vertical: 12),
                              border: OutlineInputBorder(
                                  borderRadius: BorderRadius.circular(12),
                                  borderSide: BorderSide.none),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 16),
              const Text(
                'Balance checks are informational only and do not match a payment to this invoice.',
                textAlign: TextAlign.center,
                style: TextStyle(color: Color(0xFFFBBF24), fontSize: 12),
              ),
              const SizedBox(height: 10),
              ElevatedButton(
                onPressed: _checking ? null : _checkOnChainPayment,
                style: ElevatedButton.styleFrom(
                  backgroundColor: Colors.white,
                  foregroundColor: const Color(0xFF08090C),
                  padding: const EdgeInsets.symmetric(vertical: 15),
                  shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(16)),
                ),
                child: _checking
                    ? const SizedBox(
                        width: 18,
                        height: 18,
                        child: CircularProgressIndicator(
                            strokeWidth: 2, color: Color(0xFF08090C)))
                    : const Text('View Balance Only',
                        style: TextStyle(
                            fontWeight: FontWeight.w700, fontSize: 14)),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
