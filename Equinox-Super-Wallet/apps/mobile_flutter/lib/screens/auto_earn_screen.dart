import 'package:flutter/material.dart';

class AutoEarnScreen extends StatefulWidget {
  const AutoEarnScreen({super.key});

  @override
  State<AutoEarnScreen> createState() => _AutoEarnScreenState();
}

class _AutoEarnScreenState extends State<AutoEarnScreen> {
  static const _background = Color(0xFF0B0F14);
  static const _surface = Color(0xFF131A22);
  static const _emerald = Color(0xFF10B981);
  static const _apy = 0.06;

  final _amountController = TextEditingController(text: '1000');
  double _simulatedDeposit = 0;

  double get _amount => double.tryParse(_amountController.text) ?? 0;

  @override
  void dispose() {
    _amountController.dispose();
    super.dispose();
  }

  void _simulateDeposit() {
    if (_amount <= 0) {
      _showMessage('Enter a USDT amount greater than zero.');
      return;
    }
    setState(() => _simulatedDeposit += _amount);
    _showMessage('Deposit simulated. No transaction was submitted.');
  }

  void _simulateWithdraw() {
    if (_amount <= 0) {
      _showMessage('Enter a USDT amount greater than zero.');
      return;
    }
    if (_amount > _simulatedDeposit) {
      _showMessage('The simulated balance is not high enough to withdraw.');
      return;
    }
    setState(() => _simulatedDeposit -= _amount);
    _showMessage('Withdrawal simulated. No transaction was submitted.');
  }

  void _showMessage(String message) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(message), backgroundColor: _surface),
    );
  }

  String _currency(double value) => '\$${value.toStringAsFixed(2)}';

  @override
  Widget build(BuildContext context) {
    final daily = _amount * _apy / 365;
    final monthly = _amount * _apy / 12;
    final yearly = _amount * _apy;

    return Scaffold(
      backgroundColor: _background,
      appBar: AppBar(
        backgroundColor: _background,
        surfaceTintColor: Colors.transparent,
        title: const Text('Auto-Earn'),
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 620),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(20, 12, 20, 28),
              children: [
                Container(
                  padding: const EdgeInsets.all(18),
                  decoration: BoxDecoration(
                    color: _surface,
                    borderRadius: BorderRadius.circular(20),
                    border: Border.all(color: _emerald.withValues(alpha: 0.25)),
                  ),
                  child: const Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Icon(Icons.savings_outlined, color: _emerald),
                          SizedBox(width: 9),
                          Expanded(
                            child: Text(
                              'Example: 6% APY',
                              style: TextStyle(
                                color: _emerald,
                                fontSize: 20,
                                fontWeight: FontWeight.w800,
                              ),
                            ),
                          ),
                        ],
                      ),
                      SizedBox(height: 12),
                      Text(
                        'Illustrative calculator only — no live yield product is connected.',
                        style: TextStyle(
                          color: Colors.white,
                          fontSize: 15,
                          height: 1.4,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 24),
                const Text(
                  'APY Calculator',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 17,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _amountController,
                  keyboardType:
                      const TextInputType.numberWithOptions(decimal: true),
                  onChanged: (_) => setState(() {}),
                  decoration: InputDecoration(
                    labelText: 'USDT amount',
                    prefixText: '\$ ',
                    filled: true,
                    fillColor: _surface,
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(14),
                      borderSide: BorderSide.none,
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 4,
                  ),
                  decoration: BoxDecoration(
                    color: _surface,
                    borderRadius: BorderRadius.circular(16),
                  ),
                  child: Column(
                    children: [
                      _YieldRow(label: 'Estimated daily', value: daily),
                      const Divider(color: Colors.white10, height: 1),
                      _YieldRow(label: 'Estimated monthly', value: monthly),
                      const Divider(color: Colors.white10, height: 1),
                      _YieldRow(label: 'Estimated yearly', value: yearly),
                    ],
                  ),
                ),
                const SizedBox(height: 8),
                const Text(
                  'Illustrative simple-interest estimate using a 6% APY assumption. This is not a live rate or offer and does not execute a deposit.',
                  style: TextStyle(
                    color: Color(0xFF87919D),
                    fontSize: 12,
                    height: 1.4,
                  ),
                ),
                const SizedBox(height: 24),
                const Text(
                  'Demo balance (simulation only)',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 17,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 10),
                Container(
                  padding: const EdgeInsets.all(16),
                  decoration: BoxDecoration(
                    color: _surface,
                    borderRadius: BorderRadius.circular(16),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Text(
                        'Simulated balance',
                        style: TextStyle(color: Color(0xFF9CA3AF)),
                      ),
                      const SizedBox(height: 4),
                      Text(
                        '${_currency(_simulatedDeposit)} USDT',
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 22,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 14),
                      Row(
                        children: [
                          Expanded(
                            child: FilledButton(
                              onPressed: _simulateDeposit,
                              style: FilledButton.styleFrom(
                                backgroundColor: _emerald,
                                foregroundColor: _background,
                              ),
                              child: const Text('Simulate deposit'),
                            ),
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: OutlinedButton(
                              onPressed: _simulateWithdraw,
                              child: const Text('Simulate withdrawal'),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      const Text(
                        'Simulation only — no wallet funds move and no transaction is sent.',
                        style: TextStyle(
                          color: Color(0xFF87919D),
                          fontSize: 12,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _YieldRow extends StatelessWidget {
  final String label;
  final double value;

  const _YieldRow({required this.label, required this.value});

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 13),
      child: Row(
        children: [
          Expanded(
            child: Text(
              label,
              style: const TextStyle(color: Color(0xFF9CA3AF), fontSize: 13),
            ),
          ),
          Text(
            '\$${value.toStringAsFixed(2)} USDT',
            style: const TextStyle(
              color: Color(0xFF10B981),
              fontWeight: FontWeight.w700,
            ),
          ),
        ],
      ),
    );
  }
}
