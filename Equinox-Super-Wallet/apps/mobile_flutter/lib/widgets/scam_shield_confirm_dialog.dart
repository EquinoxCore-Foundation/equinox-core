import 'package:flutter/material.dart';

class ScamShieldConfirmDialog extends StatelessWidget {
  const ScamShieldConfirmDialog({
    super.key,
    required this.action,
    required this.amount,
    required this.counterparty,
    required this.route,
  });

  final String action;
  final String amount;
  final String counterparty;
  final String route;

  static Future<bool?> show({
    required BuildContext context,
    required String action,
    required String amount,
    required String counterparty,
    required String route,
  }) {
    return showDialog<bool>(
      context: context,
      builder: (_) => ScamShieldConfirmDialog(
        action: action,
        amount: amount,
        counterparty: counterparty,
        route: route,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      backgroundColor: const Color(0xFF131A2A),
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(20),
        side: const BorderSide(color: Colors.white10),
      ),
      title: Row(
        children: [
          const Icon(Icons.shield_outlined, color: Color(0xFF10B981)),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              'Review $action',
              style: const TextStyle(
                color: Colors.white,
                fontSize: 18,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        ],
      ),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _PreviewRow(label: 'Amount', value: amount),
            const SizedBox(height: 12),
            _PreviewRow(label: 'To', value: counterparty),
            const SizedBox(height: 12),
            _PreviewRow(label: 'Route', value: route),
            const SizedBox(height: 16),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              decoration: BoxDecoration(
                color: const Color(0xFFFBBF24).withValues(alpha: 0.1),
                borderRadius: BorderRadius.circular(12),
                border: Border.all(
                  color: const Color(0xFFFBBF24).withValues(alpha: 0.3),
                ),
              ),
              child: const Row(
                children: [
                  Icon(Icons.warning_amber_rounded,
                      color: Color(0xFFFBBF24), size: 19),
                  SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      'Contract not checked',
                      style: TextStyle(
                        color: Color(0xFFFBBF24),
                        fontWeight: FontWeight.w700,
                        fontSize: 13,
                      ),
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 10),
            const Text(
              'No contract registry or security check was performed. This preview is not a safety verdict; review the destination independently.',
              style: TextStyle(
                color: Color(0xFF9CA3AF),
                fontSize: 11,
                height: 1.4,
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('Continue anyway'),
        ),
      ],
    );
  }
}

class _PreviewRow extends StatelessWidget {
  const _PreviewRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          label,
          style: const TextStyle(color: Color(0xFF9CA3AF), fontSize: 11),
        ),
        const SizedBox(height: 3),
        Text(
          value,
          style: const TextStyle(
            color: Colors.white,
            fontSize: 13,
            fontWeight: FontWeight.w600,
          ),
        ),
      ],
    );
  }
}
