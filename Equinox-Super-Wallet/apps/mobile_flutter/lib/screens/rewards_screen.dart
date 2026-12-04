import 'dart:convert';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

class RewardsScreen extends StatefulWidget {
  const RewardsScreen({super.key});

  @override
  State<RewardsScreen> createState() => _RewardsScreenState();
}

class _RewardsScreenState extends State<RewardsScreen>
    with SingleTickerProviderStateMixin {
  static const _background = Color(0xFF070A10);
  static const _surface = Color(0xFF131A2A);
  static const _violet = Color(0xFF7C3AED);
  static const _gold = Color(0xFFF59E0B);
  static const _storageKey = 'eqx_daily_rewards_state_v1';
  static const _storage = FlutterSecureStorage();
  static const _dailyRewards = [20, 40, 60, 80, 120, 160, 200];
  static const _spinRewards = [25, 50, 100, 250, 500];

  final Random _random = Random();
  late final AnimationController _spinController;
  _RewardsData _data = _RewardsData.empty('');
  bool _loading = true;
  bool _saving = false;
  bool _spinning = false;
  String? _storageError;
  int? _pendingSpinReward;
  double _rotationStart = 0;
  double _rotationDelta = 0;

  String get _today => _dateKey(DateTime.now());
  String get _yesterday {
    final now = DateTime.now();
    return _dateKey(DateTime(now.year, now.month, now.day - 1));
  }

  bool get _claimedToday => _data.lastClaimDate == _today;
  bool get _spunToday => _data.lastSpinDate == _today;
  bool get _canInteract => !_loading && !_saving && _storageError == null;

  @override
  void initState() {
    super.initState();
    _spinController = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 4200),
    )..addStatusListener(_handleSpinStatus);
    _loadState();
  }

  @override
  void dispose() {
    _spinController.dispose();
    super.dispose();
  }

  static String _dateKey(DateTime date) =>
      '${date.year.toString().padLeft(4, '0')}-'
      '${date.month.toString().padLeft(2, '0')}-'
      '${date.day.toString().padLeft(2, '0')}';

  String _newReferralCode() {
    final suffix =
        DateTime.now().microsecondsSinceEpoch.toRadixString(36).toUpperCase();
    return 'EQX-${suffix.substring(suffix.length - 7)}';
  }

  Future<void> _loadState() async {
    try {
      final raw = await _storage.read(key: _storageKey);
      final loaded = raw == null
          ? _RewardsData.empty(_newReferralCode())
          : _RewardsData.fromJson(jsonDecode(raw));
      if (raw == null) {
        await _storage.write(
            key: _storageKey, value: jsonEncode(loaded.toJson()));
      }
      if (!mounted) return;
      setState(() {
        _data = loaded;
        _loading = false;
        _storageError = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _storageError = 'Could not load saved rewards: $error';
      });
    }
  }

  Future<bool> _saveState(_RewardsData updated) async {
    setState(() {
      _saving = true;
      _storageError = null;
    });
    try {
      await _storage.write(
        key: _storageKey,
        value: jsonEncode(updated.toJson()),
      );
      if (!mounted) return false;
      setState(() {
        _data = updated;
        _saving = false;
      });
      return true;
    } catch (error) {
      if (!mounted) return false;
      setState(() {
        _saving = false;
        _storageError = 'Could not save your rewards: $error';
      });
      _showMessage('Could not save rewards. Please try again.');
      return false;
    }
  }

  int _nextStreakDay() {
    if (_claimedToday) return _data.streakCount;
    if (_data.lastClaimDate == _yesterday) {
      return (_data.streakCount % _dailyRewards.length) + 1;
    }
    return 1;
  }

  int get _streakProgress {
    if (_claimedToday || _data.lastClaimDate == _yesterday) {
      return _data.streakCount;
    }
    return 0;
  }

  Future<void> _claimDailyReward() async {
    if (!_canInteract) return;
    if (_claimedToday) {
      _showMessage('Your daily check-in is already claimed.');
      return;
    }

    final day = _nextStreakDay();
    final reward = _dailyRewards[day - 1];
    final updated = _data.copyWith(
      points: _data.points + reward,
      streakCount: day,
      lastClaimDate: _today,
    );
    if (await _saveState(updated) && mounted) {
      _showMessage('Day $day claimed! +$reward EQX Points');
    }
  }

  Future<void> _spin() async {
    if (!_canInteract || _spinning) return;
    if (_spunToday) {
      _showMessage('Your free Lucky Spin is already used today.');
      return;
    }

    final rewardIndex = _random.nextInt(_spinRewards.length);
    final reward = _spinRewards[rewardIndex];
    final sectorSweep = 2 * pi / _spinRewards.length;
    final stopOffset = (2 * pi - (rewardIndex + 0.5) * sectorSweep) % (2 * pi);
    final updated = _data.copyWith(
      points: _data.points + reward,
      lastSpinDate: _today,
    );

    if (!await _saveState(updated) || !mounted) return;
    setState(() {
      _pendingSpinReward = reward;
      _rotationDelta = 2 * pi * 5 + stopOffset;
      _spinning = true;
    });
    _spinController.forward(from: 0);
  }

  void _handleSpinStatus(AnimationStatus status) {
    if (status != AnimationStatus.completed || !mounted) return;
    final reward = _pendingSpinReward;
    setState(() {
      _rotationStart = (_rotationStart + _rotationDelta) % (2 * pi);
      _rotationDelta = 0;
      _spinning = false;
      _pendingSpinReward = null;
    });
    if (reward != null) _showSpinCelebration(reward);
  }

  Future<void> _showSpinCelebration(int reward) async {
    await showDialog<void>(
      context: context,
      builder: (context) => Dialog(
        backgroundColor: _surface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(24),
          side: BorderSide(color: _gold.withValues(alpha: 0.45)),
        ),
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(Icons.celebration_rounded, color: _gold, size: 48),
              const SizedBox(height: 12),
              const Text(
                'Lucky Spin!',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 22,
                  fontWeight: FontWeight.w800,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                '+$reward EQX Points',
                style: const TextStyle(
                  color: _gold,
                  fontSize: 20,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 18),
              _actionButton(
                label: 'Awesome',
                icon: Icons.check_rounded,
                onTap: () => Navigator.of(context).pop(),
              ),
            ],
          ),
        ),
      ),
    );
  }

  void _copyReferralCode() {
    Clipboard.setData(ClipboardData(text: _data.referralCode));
    HapticFeedback.lightImpact();
    _showMessage('Referral code copied');
  }

  void _showMessage(String message) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(message), backgroundColor: _surface),
    );
  }

  Widget _actionButton({
    required String label,
    required IconData icon,
    required VoidCallback onTap,
    bool enabled = true,
  }) {
    return Material(
      color: enabled ? _gold : _gold.withValues(alpha: 0.28),
      borderRadius: BorderRadius.circular(14),
      child: InkWell(
        onTap: enabled ? onTap : null,
        borderRadius: BorderRadius.circular(14),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 18, color: _background),
              const SizedBox(width: 8),
              Text(
                label,
                style: const TextStyle(
                  color: _background,
                  fontWeight: FontWeight.w800,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _glassCard({required Widget child, Color? borderColor}) {
    return Container(
      padding: const EdgeInsets.all(17),
      decoration: BoxDecoration(
        gradient: const LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [_surface, Color(0xFF0D121F)],
        ),
        borderRadius: BorderRadius.circular(20),
        border: Border.all(
          color: borderColor ?? Colors.white.withValues(alpha: 0.1),
        ),
      ),
      child: child,
    );
  }

  @override
  Widget build(BuildContext context) {
    final nextDay = _nextStreakDay();
    final nextReward = _dailyRewards[nextDay - 1];
    return Scaffold(
      backgroundColor: _background,
      appBar: AppBar(
        backgroundColor: _background,
        surfaceTintColor: Colors.transparent,
        title: const Text('Daily Spin & Rewards'),
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 640),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(18, 12, 18, 30),
              children: [
                _buildPointsCard(),
                const SizedBox(height: 14),
                _buildStreakCard(nextDay, nextReward),
                const SizedBox(height: 14),
                _buildSpinCard(),
                const SizedBox(height: 14),
                _buildReferralCard(),
                if (_storageError != null) ...[
                  const SizedBox(height: 12),
                  _glassCard(
                    borderColor: const Color(0xFFF87171).withValues(alpha: 0.4),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          _storageError!,
                          style: const TextStyle(color: Color(0xFFFCA5A5)),
                        ),
                        const SizedBox(height: 8),
                        TextButton.icon(
                          onPressed: _loading ? null : _loadState,
                          icon: const Icon(Icons.refresh_rounded),
                          label: const Text('Retry'),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildPointsCard() {
    return _glassCard(
      borderColor: _gold.withValues(alpha: 0.35),
      child: Stack(
        children: [
          Positioned(
            top: -50,
            right: -40,
            child: Container(
              width: 145,
              height: 145,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                gradient: RadialGradient(
                  colors: [_violet.withValues(alpha: 0.3), Colors.transparent],
                ),
              ),
            ),
          ),
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Row(
                children: [
                  Icon(Icons.stars_rounded, color: _gold, size: 20),
                  SizedBox(width: 8),
                  Text(
                    'LOCAL DEMO POINTS',
                    style: TextStyle(
                      color: Color(0xFFD1D5DB),
                      fontSize: 12,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 0.8,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Text(
                _loading ? 'Loading...' : '${_data.points} EQX Points',
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 27,
                  fontWeight: FontWeight.w800,
                  letterSpacing: -0.5,
                ),
              ),
              const SizedBox(height: 5),
              const Text(
                'Stored on this device only. These points are not EQX tokens and are not recorded on-chain.',
                style: TextStyle(color: Color(0xFF9CA3AF), fontSize: 12),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildStreakCard(int nextDay, int nextReward) {
    final progress = _streakProgress;
    return _glassCard(
      borderColor: _violet.withValues(alpha: 0.35),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            children: [
              Icon(Icons.calendar_month_rounded, color: _violet, size: 20),
              SizedBox(width: 8),
              Expanded(
                child: Text(
                  'Daily Check-In Streak',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 16,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Text(
                '7-day cycle',
                style: TextStyle(color: Color(0xFF9CA3AF), fontSize: 11),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Text(
            _claimedToday
                ? 'Day $progress complete — come back tomorrow'
                : 'Check in today for Day $nextDay',
            style: const TextStyle(color: Color(0xFFB7C0CF), fontSize: 12),
          ),
          const SizedBox(height: 14),
          GridView.builder(
            shrinkWrap: true,
            physics: const NeverScrollableScrollPhysics(),
            itemCount: _dailyRewards.length,
            gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
              crossAxisCount: 4,
              crossAxisSpacing: 8,
              mainAxisSpacing: 8,
              childAspectRatio: 1.65,
            ),
            itemBuilder: (context, index) {
              final day = index + 1;
              final complete = day <= progress;
              final isNext = !_claimedToday && day == nextDay;
              return Container(
                decoration: BoxDecoration(
                  color: complete
                      ? _violet.withValues(alpha: 0.25)
                      : isNext
                          ? _gold.withValues(alpha: 0.12)
                          : const Color(0xFF0B0F19),
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(
                    color: complete
                        ? _violet.withValues(alpha: 0.55)
                        : isNext
                            ? _gold.withValues(alpha: 0.6)
                            : Colors.white10,
                  ),
                ),
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Text(
                      'Day $day',
                      style: const TextStyle(
                        color: Color(0xFFCBD5E1),
                        fontSize: 10,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      '+${_dailyRewards[index]}',
                      style: TextStyle(
                        color: isNext || complete ? _gold : Colors.white,
                        fontSize: 12,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ],
                ),
              );
            },
          ),
          const SizedBox(height: 14),
          SizedBox(
            width: double.infinity,
            child: Center(
              child: _actionButton(
                label: _claimedToday
                    ? 'Claimed Today'
                    : 'Claim Day $nextDay (+$nextReward)',
                icon: _claimedToday
                    ? Icons.check_circle_outline_rounded
                    : Icons.card_giftcard_rounded,
                enabled: _canInteract && !_claimedToday,
                onTap: _claimDailyReward,
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildSpinCard() {
    return _glassCard(
      borderColor: _gold.withValues(alpha: 0.28),
      child: Column(
        children: [
          const Row(
            children: [
              Icon(Icons.casino_rounded, color: _gold, size: 20),
              SizedBox(width: 8),
              Expanded(
                child: Text(
                  'Lucky Spin',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 16,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Text(
                '1 free spin / day',
                style: TextStyle(color: Color(0xFF9CA3AF), fontSize: 11),
              ),
            ],
          ),
          const SizedBox(height: 6),
          const Text(
            'Win 25, 50, 100, 250 or 500 EQX Points',
            style: TextStyle(color: Color(0xFFB7C0CF), fontSize: 12),
          ),
          const SizedBox(height: 14),
          SizedBox(
            width: 252,
            height: 252,
            child: Stack(
              alignment: Alignment.center,
              clipBehavior: Clip.none,
              children: [
                AnimatedBuilder(
                  animation: _spinController,
                  builder: (context, child) => Transform.rotate(
                    angle: _rotationStart +
                        _rotationDelta *
                            Curves.decelerate.transform(
                              _spinController.value,
                            ),
                    child: child,
                  ),
                  child: CustomPaint(
                    size: const Size.square(238),
                    painter: _SpinWheelPainter(_spinRewards),
                  ),
                ),
                const Positioned(
                  top: -5,
                  child: Icon(
                    Icons.arrow_drop_down_rounded,
                    color: _gold,
                    size: 40,
                    shadows: [Shadow(color: Colors.black54, blurRadius: 5)],
                  ),
                ),
                Container(
                  width: 58,
                  height: 58,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: _background,
                    border: Border.all(color: _gold, width: 2),
                    boxShadow: const [
                      BoxShadow(color: Colors.black45, blurRadius: 8),
                    ],
                  ),
                  child: const Icon(
                    Icons.stars_rounded,
                    color: _gold,
                    size: 27,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          _actionButton(
            label: _spinning
                ? 'Spinning...'
                : _spunToday
                    ? 'Come Back Tomorrow'
                    : 'Spin for Points',
            icon: _spinning
                ? Icons.autorenew_rounded
                : _spunToday
                    ? Icons.check_circle_outline_rounded
                    : Icons.casino_rounded,
            enabled: _canInteract && !_spinning && !_spunToday,
            onTap: _spin,
          ),
        ],
      ),
    );
  }

  Widget _buildReferralCard() {
    return _glassCard(
      borderColor: _violet.withValues(alpha: 0.28),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            children: [
              Icon(Icons.people_alt_rounded, color: _violet, size: 20),
              SizedBox(width: 8),
              Text(
                'Invite Friends',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 16,
                  fontWeight: FontWeight.w700,
                ),
              ),
            ],
          ),
          const SizedBox(height: 7),
          const Text(
            'Referral rewards are not connected; this sample code does not track signups or award points.',
            style: TextStyle(color: Color(0xFFB7C0CF), fontSize: 12),
          ),
          const SizedBox(height: 12),
          Material(
            color: const Color(0xFF0B0F19),
            borderRadius: BorderRadius.circular(13),
            child: InkWell(
              onTap: _loading ? null : _copyReferralCode,
              borderRadius: BorderRadius.circular(13),
              child: Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 13, vertical: 9),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(13),
                  border: Border.all(color: Colors.white10),
                ),
                child: Row(
                  children: [
                    const Icon(Icons.confirmation_number_outlined,
                        color: _gold, size: 18),
                    const SizedBox(width: 9),
                    Expanded(
                      child: Text(
                        _loading ? 'Loading code...' : _data.referralCode,
                        style: const TextStyle(
                          color: Colors.white,
                          fontFamily: 'monospace',
                          fontWeight: FontWeight.w700,
                          letterSpacing: 0.6,
                        ),
                      ),
                    ),
                    const Icon(Icons.copy_rounded, color: _violet, size: 18),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: 8),
          const Text(
            'This code is generated locally and is not linked to an account.',
            style: TextStyle(color: Color(0xFF7F8998), fontSize: 10),
          ),
        ],
      ),
    );
  }
}

class _RewardsData {
  const _RewardsData({
    required this.points,
    required this.streakCount,
    required this.lastClaimDate,
    required this.lastSpinDate,
    required this.referralCode,
  });

  factory _RewardsData.empty(String referralCode) => _RewardsData(
        points: 0,
        streakCount: 0,
        lastClaimDate: null,
        lastSpinDate: null,
        referralCode: referralCode,
      );

  factory _RewardsData.fromJson(Object? value) {
    if (value is! Map) {
      throw const FormatException('Saved rewards must be an object.');
    }
    final json = Map<String, dynamic>.from(value);
    final points = json['points'];
    final streakCount = json['streakCount'];
    final referralCode = json['referralCode'];
    final lastClaimDate = json['lastClaimDate'];
    final lastSpinDate = json['lastSpinDate'];
    if (points is! int ||
        points < 0 ||
        streakCount is! int ||
        streakCount < 0 ||
        streakCount > 7 ||
        referralCode is! String ||
        referralCode.isEmpty ||
        (lastClaimDate == null && streakCount != 0) ||
        (lastClaimDate != null && streakCount == 0) ||
        !_isValidDate(lastClaimDate) ||
        !_isValidDate(lastSpinDate)) {
      throw const FormatException('Saved rewards data is invalid.');
    }
    return _RewardsData(
      points: points,
      streakCount: streakCount,
      lastClaimDate: lastClaimDate as String?,
      lastSpinDate: lastSpinDate as String?,
      referralCode: referralCode,
    );
  }

  final int points;
  final int streakCount;
  final String? lastClaimDate;
  final String? lastSpinDate;
  final String referralCode;

  static bool _isValidDate(Object? value) =>
      value == null || (value is String && DateTime.tryParse(value) != null);

  _RewardsData copyWith({
    int? points,
    int? streakCount,
    String? lastClaimDate,
    String? lastSpinDate,
  }) =>
      _RewardsData(
        points: points ?? this.points,
        streakCount: streakCount ?? this.streakCount,
        lastClaimDate: lastClaimDate ?? this.lastClaimDate,
        lastSpinDate: lastSpinDate ?? this.lastSpinDate,
        referralCode: referralCode,
      );

  Map<String, Object?> toJson() => {
        'points': points,
        'streakCount': streakCount,
        'lastClaimDate': lastClaimDate,
        'lastSpinDate': lastSpinDate,
        'referralCode': referralCode,
      };
}

class _SpinWheelPainter extends CustomPainter {
  const _SpinWheelPainter(this.rewards);

  final List<int> rewards;
  static const _gold = Color(0xFFF59E0B);
  static const _colors = [
    Color(0xFF7C3AED),
    Color(0xFF4C1D95),
    Color(0xFFF59E0B),
    Color(0xFF6D28D9),
    Color(0xFFB45309),
  ];

  @override
  void paint(Canvas canvas, Size size) {
    final center = Offset(size.width / 2, size.height / 2);
    final radius = size.shortestSide / 2;
    final bounds = Rect.fromCircle(center: center, radius: radius);
    final sweep = 2 * pi / rewards.length;
    final borderPaint = Paint()
      ..color = const Color(0xFF070A10)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2;

    for (var index = 0; index < rewards.length; index++) {
      final start = -pi / 2 + index * sweep;
      canvas.drawArc(
        bounds,
        start,
        sweep,
        true,
        Paint()..color = _colors[index % _colors.length],
      );
      canvas.drawArc(bounds, start, sweep, true, borderPaint);

      final label = TextPainter(
        text: TextSpan(
          text: '+${rewards[index]}',
          style: const TextStyle(
            color: Colors.white,
            fontSize: 12,
            fontWeight: FontWeight.w800,
            shadows: [Shadow(color: Colors.black54, blurRadius: 3)],
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final angle = start + sweep / 2;
      final labelCenter = center +
          Offset(cos(angle) * radius * 0.64, sin(angle) * radius * 0.64);
      label.paint(
        canvas,
        Offset(
          labelCenter.dx - label.width / 2,
          labelCenter.dy - label.height / 2,
        ),
      );
    }

    canvas.drawCircle(
      center,
      radius,
      Paint()
        ..color = _gold
        ..style = PaintingStyle.stroke
        ..strokeWidth = 3,
    );
  }

  @override
  bool shouldRepaint(covariant _SpinWheelPainter oldDelegate) =>
      oldDelegate.rewards != rewards;
}
