import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

class CryptoSipScreen extends StatefulWidget {
  const CryptoSipScreen({super.key});

  @override
  State<CryptoSipScreen> createState() => _CryptoSipScreenState();
}

class _CryptoSipScreenState extends State<CryptoSipScreen> {
  static const _background = Color(0xFF0B0F14);
  static const _surface = Color(0xFF131A22);
  static const _emerald = Color(0xFF10B981);
  static const _storageKey = 'eqx_crypto_sip_plans_v1';
  static const _storage = FlutterSecureStorage();
  static const _coins = ['BTC', 'ETH', 'SOL', 'EQX'];
  static const _presetAmounts = [5.0, 10.0, 25.0];
  static const _frequencies = ['Daily', 'Weekly', 'Monthly'];

  final _customAmountController = TextEditingController();
  final List<_SipPlan> _plans = [];
  String _coin = _coins.first;
  String _frequency = _frequencies[1];
  double? _selectedAmount = 10;
  bool _loading = true;
  bool _saving = false;
  String? _storageError;

  @override
  void initState() {
    super.initState();
    _loadPlans();
  }

  @override
  void dispose() {
    _customAmountController.dispose();
    super.dispose();
  }

  Future<void> _loadPlans() async {
    try {
      final rawPlans = await _storage.read(key: _storageKey);
      final decoded = rawPlans == null ? <dynamic>[] : jsonDecode(rawPlans);
      if (decoded is! List) {
        throw const FormatException('Stored SIP plans must be a list.');
      }
      final loaded = decoded.map((item) {
        if (item is! Map) {
          throw const FormatException('A stored SIP plan is invalid.');
        }
        return _SipPlan.fromJson(Map<String, dynamic>.from(item));
      }).toList();
      if (!mounted) return;
      setState(() {
        _plans
          ..clear()
          ..addAll(loaded);
        _loading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _storageError = 'Could not load saved SIP plans: $error';
      });
    }
  }

  Future<void> _savePlans(List<_SipPlan> updatedPlans) async {
    setState(() {
      _saving = true;
      _storageError = null;
    });
    try {
      final encoded =
          jsonEncode(updatedPlans.map((plan) => plan.toJson()).toList());
      await _storage.write(key: _storageKey, value: encoded);
      if (!mounted) return;
      setState(() {
        _plans
          ..clear()
          ..addAll(updatedPlans);
        _saving = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _storageError = 'Could not save SIP plans: $error';
      });
    }
  }

  Future<void> _createPlan() async {
    final amount =
        _selectedAmount ?? double.tryParse(_customAmountController.text.trim());
    if (amount == null || !amount.isFinite || amount <= 0) {
      _showMessage('Enter a custom USDT amount greater than zero.');
      return;
    }
    final plan = _SipPlan(
      id: DateTime.now().microsecondsSinceEpoch.toString(),
      coin: _coin,
      amount: amount,
      frequency: _frequency,
      paused: false,
    );
    await _savePlans([plan, ..._plans]);
  }

  Future<void> _togglePause(_SipPlan plan) async {
    final updated = _plans
        .map((item) =>
            item.id == plan.id ? item.copyWith(paused: !item.paused) : item)
        .toList();
    await _savePlans(updated);
  }

  Future<void> _cancelPlan(_SipPlan plan) async {
    await _savePlans(_plans.where((item) => item.id != plan.id).toList());
  }

  void _runTest(_SipPlan plan) {
    final fee = plan.amount * 0.0035;
    _showMessage(
      'Test run simulated: \$${plan.amount.toStringAsFixed(2)} USDT to '
      '${plan.coin} (estimated swap fee \$${fee.toStringAsFixed(2)}). '
      'No swap was submitted.',
    );
  }

  void _showMessage(String message) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(message), backgroundColor: _surface),
    );
  }

  @override
  Widget build(BuildContext context) {
    final customSelected = _selectedAmount == null;
    final amount = customSelected
        ? double.tryParse(_customAmountController.text.trim()) ?? 0
        : _selectedAmount!;

    return Scaffold(
      backgroundColor: _background,
      appBar: AppBar(
        backgroundColor: _background,
        surfaceTintColor: Colors.transparent,
        title: const Text('Crypto SIP'),
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 620),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(20, 12, 20, 28),
              children: [
                const Text(
                  'Build a recurring investment plan',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 19,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 6),
                const Text(
                  'Choose an asset, amount, and schedule for your SIP plan.',
                  style: TextStyle(color: Color(0xFF9CA3AF), height: 1.4),
                ),
                const SizedBox(height: 10),
                const Text(
                  'Demo only: plans are stored on this device. No recurring order or swap is submitted; fee estimates are illustrative.',
                  style: TextStyle(
                    color: Color(0xFFFBBF24),
                    fontSize: 12,
                    height: 1.4,
                  ),
                ),
                const SizedBox(height: 22),
                const _FieldLabel('Target coin'),
                const SizedBox(height: 9),
                Wrap(
                  spacing: 9,
                  runSpacing: 8,
                  children: _coins.map((coin) {
                    return _ChoiceChip(
                      label: coin,
                      selected: _coin == coin,
                      onSelected: () => setState(() => _coin = coin),
                    );
                  }).toList(),
                ),
                const SizedBox(height: 20),
                const _FieldLabel('USDT amount'),
                const SizedBox(height: 9),
                Wrap(
                  spacing: 9,
                  runSpacing: 8,
                  children: [
                    ..._presetAmounts.map((value) {
                      return _ChoiceChip(
                        label: '\$${value.toStringAsFixed(0)}',
                        selected: _selectedAmount == value,
                        onSelected: () =>
                            setState(() => _selectedAmount = value),
                      );
                    }),
                    _ChoiceChip(
                      label: 'Custom',
                      selected: customSelected,
                      onSelected: () => setState(() => _selectedAmount = null),
                    ),
                  ],
                ),
                if (customSelected) ...[
                  const SizedBox(height: 10),
                  TextField(
                    controller: _customAmountController,
                    keyboardType:
                        const TextInputType.numberWithOptions(decimal: true),
                    onChanged: (_) => setState(() {}),
                    decoration: InputDecoration(
                      labelText: 'Custom USDT amount',
                      prefixText: '\$ ',
                      filled: true,
                      fillColor: _surface,
                      border: OutlineInputBorder(
                        borderRadius: BorderRadius.circular(14),
                        borderSide: BorderSide.none,
                      ),
                    ),
                  ),
                ],
                const SizedBox(height: 12),
                Container(
                  padding: const EdgeInsets.all(13),
                  decoration: BoxDecoration(
                    color: _emerald.withValues(alpha: 0.08),
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(color: _emerald.withValues(alpha: 0.2)),
                  ),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Icon(Icons.info_outline, color: _emerald, size: 18),
                      const SizedBox(width: 9),
                      Expanded(
                        child: Text(
                          'Illustrative 0.35% fee estimate: \$${(amount * 0.0035).toStringAsFixed(2)} per run. Actual fees may differ.',
                          style: const TextStyle(
                            color: Color(0xFFD1D5DB),
                            fontSize: 12,
                            height: 1.4,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 20),
                const _FieldLabel('Frequency'),
                const SizedBox(height: 9),
                Wrap(
                  spacing: 9,
                  runSpacing: 8,
                  children: _frequencies.map((frequency) {
                    return _ChoiceChip(
                      label: frequency,
                      selected: _frequency == frequency,
                      onSelected: () => setState(() => _frequency = frequency),
                    );
                  }).toList(),
                ),
                const SizedBox(height: 20),
                FilledButton.icon(
                  onPressed: _loading || _saving ? null : _createPlan,
                  icon: const Icon(Icons.add_rounded),
                  label: Text(_saving ? 'Saving…' : 'Create SIP Plan'),
                  style: FilledButton.styleFrom(
                    backgroundColor: _emerald,
                    foregroundColor: _background,
                    minimumSize: const Size.fromHeight(48),
                    textStyle: const TextStyle(fontWeight: FontWeight.w700),
                  ),
                ),
                const SizedBox(height: 26),
                const Text(
                  'Your plans',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 17,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                if (_storageError != null) ...[
                  const SizedBox(height: 10),
                  Text(
                    _storageError!,
                    style: const TextStyle(color: Color(0xFFF87171)),
                  ),
                ],
                if (_loading)
                  const Padding(
                    padding: EdgeInsets.all(24),
                    child: Center(
                      child: CircularProgressIndicator(color: _emerald),
                    ),
                  )
                else if (_plans.isEmpty)
                  const Padding(
                    padding: EdgeInsets.only(top: 10),
                    child: Text(
                      'No SIP plans yet.',
                      style: TextStyle(color: Color(0xFF9CA3AF)),
                    ),
                  )
                else
                  ..._plans.map(_buildPlanCard),
                const SizedBox(height: 12),
                const Text(
                  'Plans are saved on this device. Run Now (Test) only simulates the action; it does not place an order or send a transaction.',
                  style: TextStyle(
                    color: Color(0xFF87919D),
                    fontSize: 12,
                    height: 1.4,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildPlanCard(_SipPlan plan) {
    return Container(
      margin: const EdgeInsets.only(top: 12),
      padding: const EdgeInsets.all(15),
      decoration: BoxDecoration(
        color: _surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: Colors.white.withValues(alpha: 0.06)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 38,
                height: 38,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: _emerald.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(12),
                ),
                child: Text(
                  plan.coin,
                  style: const TextStyle(
                    color: _emerald,
                    fontSize: 10,
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ),
              const SizedBox(width: 11),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      '\$${plan.amount.toStringAsFixed(2)} USDT → ${plan.coin}',
                      style: const TextStyle(
                        color: Colors.white,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      '${plan.frequency} · ${plan.paused ? 'Paused' : 'Active'}',
                      style: TextStyle(
                        color: plan.paused ? const Color(0xFFFBBF24) : _emerald,
                        fontSize: 12,
                      ),
                    ),
                  ],
                ),
              ),
              IconButton(
                tooltip: plan.paused ? 'Resume plan' : 'Pause plan',
                onPressed: _saving ? null : () => _togglePause(plan),
                icon: Icon(
                  plan.paused ? Icons.play_arrow_rounded : Icons.pause_rounded,
                  color: Colors.white70,
                ),
              ),
              IconButton(
                tooltip: 'Cancel plan',
                onPressed: _saving ? null : () => _cancelPlan(plan),
                icon: const Icon(Icons.close_rounded, color: Color(0xFFF87171)),
              ),
            ],
          ),
          const SizedBox(height: 8),
          SizedBox(
            width: double.infinity,
            child: OutlinedButton(
              onPressed: _saving || plan.paused ? null : () => _runTest(plan),
              child: const Text('Run Now (Test)'),
            ),
          ),
        ],
      ),
    );
  }
}

class _SipPlan {
  final String id;
  final String coin;
  final double amount;
  final String frequency;
  final bool paused;

  const _SipPlan({
    required this.id,
    required this.coin,
    required this.amount,
    required this.frequency,
    required this.paused,
  });

  factory _SipPlan.fromJson(Map<String, dynamic> json) {
    final amount = (json['amount'] as num?)?.toDouble();
    if (amount == null ||
        !amount.isFinite ||
        amount <= 0 ||
        json['id'] is! String ||
        json['coin'] is! String ||
        json['frequency'] is! String ||
        json['paused'] is! bool) {
      throw const FormatException('A stored SIP plan has invalid fields.');
    }
    return _SipPlan(
      id: json['id'] as String,
      coin: json['coin'] as String,
      amount: amount,
      frequency: json['frequency'] as String,
      paused: json['paused'] as bool,
    );
  }

  _SipPlan copyWith({bool? paused}) => _SipPlan(
        id: id,
        coin: coin,
        amount: amount,
        frequency: frequency,
        paused: paused ?? this.paused,
      );

  Map<String, dynamic> toJson() => {
        'id': id,
        'coin': coin,
        'amount': amount,
        'frequency': frequency,
        'paused': paused,
      };
}

class _FieldLabel extends StatelessWidget {
  final String label;

  const _FieldLabel(this.label);

  @override
  Widget build(BuildContext context) {
    return Text(
      label,
      style: const TextStyle(color: Colors.white, fontWeight: FontWeight.w600),
    );
  }
}

class _ChoiceChip extends StatelessWidget {
  final String label;
  final bool selected;
  final VoidCallback onSelected;

  const _ChoiceChip({
    required this.label,
    required this.selected,
    required this.onSelected,
  });

  @override
  Widget build(BuildContext context) {
    return ChoiceChip(
      label: Text(label),
      selected: selected,
      onSelected: (_) => onSelected(),
      selectedColor: const Color(0xFF10B981),
      backgroundColor: const Color(0xFF131A22),
      side: BorderSide(
        color: selected ? const Color(0xFF10B981) : Colors.white12,
      ),
      labelStyle: TextStyle(
        color: selected ? const Color(0xFF0B0F14) : const Color(0xFFD1D5DB),
        fontWeight: FontWeight.w600,
      ),
    );
  }
}
