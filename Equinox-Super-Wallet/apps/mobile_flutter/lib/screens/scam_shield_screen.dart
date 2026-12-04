import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

class ScamShieldScreen extends StatefulWidget {
  const ScamShieldScreen({super.key});

  @override
  State<ScamShieldScreen> createState() => _ScamShieldScreenState();
}

class _ScamShieldScreenState extends State<ScamShieldScreen> {
  static const _background = Color(0xFF070A10);
  static const _surface = Color(0xFF131A2A);
  static const _emerald = Color(0xFF10B981);
  static const _violet = Color(0xFF7C3AED);
  static const _storageKey = 'eqx_scam_shield_revoked_approvals_v1';
  static const _storage = FlutterSecureStorage();
  static const List<_Approval> _sampleApprovals = [
    _Approval(
      id: 'sample-router-usdc',
      spender: 'Sample DEX Router',
      address: '0x71C7...B2F1',
      token: 'USDC',
      allowance: 'Unlimited',
      risk: _ApprovalRisk.medium,
    ),
    _Approval(
      id: 'sample-vault-usdt',
      spender: 'Sample Yield Vault',
      address: '0xA3E8...91D0',
      token: 'USDT',
      allowance: '25,000 USDT',
      risk: _ApprovalRisk.low,
    ),
    _Approval(
      id: 'sample-unknown-eqx',
      spender: 'Unverified Contract',
      address: '0x9F24...0C7A',
      token: 'EQX',
      allowance: 'Unlimited',
      risk: _ApprovalRisk.high,
    ),
  ];

  List<_Approval> _activeApprovals = _sampleApprovals;
  bool _loading = true;
  bool _saving = false;
  String? _storageError;

  int get _securityScore {
    return _activeApprovals.length == _sampleApprovals.length ? 98 : 100;
  }

  @override
  void initState() {
    super.initState();
    _loadRevokedApprovals();
  }

  Future<void> _loadRevokedApprovals() async {
    try {
      final raw = await _storage.read(key: _storageKey);
      final decoded = raw == null ? <dynamic>[] : jsonDecode(raw);
      if (decoded is! List || decoded.any((item) => item is! String)) {
        throw const FormatException('Stored revoked approvals are invalid.');
      }
      final revokedIds = decoded.cast<String>().toSet();
      if (!mounted) return;
      setState(() {
        _activeApprovals = _sampleApprovals
            .where((approval) => !revokedIds.contains(approval.id))
            .toList();
        _loading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _storageError = 'Could not load local approval state: $error';
      });
    }
  }

  Future<void> _revoke(_Approval approval) async {
    final revokedIds = _sampleApprovals
        .where(
            (item) => !_activeApprovals.any((active) => active.id == item.id))
        .map((item) => item.id)
        .toSet()
      ..add(approval.id);
    setState(() {
      _saving = true;
      _storageError = null;
    });
    try {
      await _storage.write(
        key: _storageKey,
        value: jsonEncode(revokedIds.toList()),
      );
      if (!mounted) return;
      setState(() {
        _activeApprovals =
            _activeApprovals.where((item) => item.id != approval.id).toList();
        _saving = false;
      });
      _showMessage(
        'Removed sample locally: ${approval.spender}. Sample indicator: 100/100. No on-chain transaction was sent.',
      );
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _storageError = 'Could not save the local revoke: $error';
      });
      _showMessage('Could not revoke locally. Please try again.');
    }
  }

  void _showMessage(String message) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(message), backgroundColor: _surface),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: _background,
      appBar: AppBar(
        backgroundColor: _background,
        surfaceTintColor: Colors.transparent,
        title: const Text('Scam Shield'),
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 680),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(18, 12, 18, 28),
              children: [
                _buildScoreCard(),
                const SizedBox(height: 14),
                Container(
                  padding: const EdgeInsets.all(13),
                  decoration: BoxDecoration(
                    color: _violet.withValues(alpha: 0.1),
                    borderRadius: BorderRadius.circular(14),
                    border: Border.all(color: _violet.withValues(alpha: 0.25)),
                  ),
                  child: const Text(
                    'Sample approvals are stored locally for this demo. No live chain approvals are fetched, and removing a sample does not submit an on-chain transaction.',
                    style: TextStyle(
                      color: Color(0xFFC4B5FD),
                      fontSize: 12,
                      height: 1.4,
                    ),
                  ),
                ),
                const SizedBox(height: 22),
                const Text(
                  'Sample token approvals',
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
                    padding: EdgeInsets.all(28),
                    child: Center(
                      child: CircularProgressIndicator(color: _emerald),
                    ),
                  )
                else if (_activeApprovals.isEmpty)
                  Container(
                    margin: const EdgeInsets.only(top: 12),
                    padding: const EdgeInsets.all(18),
                    decoration: BoxDecoration(
                      color: _surface,
                      borderRadius: BorderRadius.circular(16),
                      border: Border.all(color: Colors.white10),
                    ),
                    child: const Row(
                      children: [
                        Icon(Icons.info_outline_rounded,
                            color: _emerald, size: 22),
                        SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            'No active sample approvals. Sample indicator is 100/100.',
                            style: TextStyle(color: Colors.white),
                          ),
                        ),
                      ],
                    ),
                  )
                else
                  ..._activeApprovals.map(_buildApprovalCard),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildScoreCard() {
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(
        gradient: const LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [_surface, Color(0xFF0D121F)],
        ),
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: _emerald.withValues(alpha: 0.28)),
        boxShadow: [
          BoxShadow(
            color: _emerald.withValues(alpha: 0.08),
            blurRadius: 24,
            offset: const Offset(0, 8),
          ),
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            children: [
              Icon(Icons.shield_rounded, color: _emerald, size: 20),
              SizedBox(width: 8),
              Expanded(
                child: Text(
                  'Sample Risk Indicator',
                  style: TextStyle(
                    color: Color(0xFFD1D5DB),
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              Icon(Icons.auto_awesome_rounded, color: _violet, size: 18),
            ],
          ),
          const SizedBox(height: 12),
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Text(
                '$_securityScore',
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 36,
                  height: 1,
                  fontWeight: FontWeight.w800,
                ),
              ),
              const Padding(
                padding: EdgeInsets.only(left: 4, bottom: 3),
                child: Text(
                  '/100',
                  style: TextStyle(
                    color: Color(0xFF9CA3AF),
                    fontSize: 15,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              const Spacer(),
              Text(
                _securityScore == 100 ? 'No sample approvals' : 'Sample only',
                style: const TextStyle(
                  color: _emerald,
                  fontSize: 12,
                  fontWeight: FontWeight.w700,
                ),
              ),
            ],
          ),
          const SizedBox(height: 13),
          const Text(
            'Demo indicator only; it is not a wallet security assessment.',
            style: TextStyle(color: Color(0xFF9CA3AF), fontSize: 11),
          ),
          const SizedBox(height: 8),
          ClipRRect(
            borderRadius: BorderRadius.circular(10),
            child: LinearProgressIndicator(
              value: _securityScore / 100,
              minHeight: 6,
              backgroundColor: Colors.white10,
              valueColor: const AlwaysStoppedAnimation<Color>(_emerald),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildApprovalCard(_Approval approval) {
    final riskColor = switch (approval.risk) {
      _ApprovalRisk.low => _emerald,
      _ApprovalRisk.medium => const Color(0xFFFBBF24),
      _ApprovalRisk.high => const Color(0xFFF87171),
    };

    return Container(
      margin: const EdgeInsets.only(top: 12),
      padding: const EdgeInsets.all(15),
      decoration: BoxDecoration(
        color: _surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: Colors.white10),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 38,
                height: 38,
                decoration: BoxDecoration(
                  color: _violet.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(12),
                ),
                child: const Icon(
                  Icons.hub_outlined,
                  color: _violet,
                  size: 19,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      approval.spender,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      approval.address,
                      style: const TextStyle(
                        color: Color(0xFF9CA3AF),
                        fontFamily: 'monospace',
                        fontSize: 11,
                      ),
                    ),
                  ],
                ),
              ),
              _RiskBadge(label: approval.risk.label, color: riskColor),
            ],
          ),
          const SizedBox(height: 13),
          Row(
            children: [
              const Icon(
                Icons.token_outlined,
                color: Color(0xFF9CA3AF),
                size: 16,
              ),
              const SizedBox(width: 7),
              Expanded(
                child: Text(
                  '${approval.token} allowance',
                  style: const TextStyle(
                    color: Color(0xFF9CA3AF),
                    fontSize: 12,
                  ),
                ),
              ),
              Text(
                approval.allowance,
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          SizedBox(
            width: double.infinity,
            child: OutlinedButton.icon(
              onPressed: _saving ? null : () => _revoke(approval),
              icon: const Icon(Icons.block_rounded, size: 16),
              label: Text(_saving ? 'Updating…' : 'Remove Sample'),
              style: OutlinedButton.styleFrom(
                foregroundColor: const Color(0xFFF87171),
                side: BorderSide(
                  color: const Color(0xFFF87171).withValues(alpha: 0.45),
                ),
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(11),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

enum _ApprovalRisk {
  low('Low'),
  medium('Medium'),
  high('High');

  const _ApprovalRisk(this.label);

  final String label;
}

class _Approval {
  const _Approval({
    required this.id,
    required this.spender,
    required this.address,
    required this.token,
    required this.allowance,
    required this.risk,
  });

  final String id;
  final String spender;
  final String address;
  final String token;
  final String allowance;
  final _ApprovalRisk risk;
}

class _RiskBadge extends StatelessWidget {
  const _RiskBadge({required this.label, required this.color});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(20),
        border: Border.all(color: color.withValues(alpha: 0.32)),
      ),
      child: Text(
        label,
        style: TextStyle(
          color: color,
          fontSize: 10,
          fontWeight: FontWeight.w700,
        ),
      ),
    );
  }
}
