import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:forui/forui.dart';
import 'package:http/http.dart' as http;
import 'eqx_multichain_vault.dart';
import 'services/network_controller.dart';
import 'services/theme_controller.dart';
import 'widgets/network_switcher_pill.dart';

class _LaunchToken {
  final String assetId;
  final String name;
  final String ticker;
  final String supply;

  const _LaunchToken({
    required this.assetId,
    required this.name,
    required this.ticker,
    required this.supply,
  });
}

class EqxLaunchpadTab extends StatefulWidget {
  const EqxLaunchpadTab({super.key});

  @override
  State<EqxLaunchpadTab> createState() => _EqxLaunchpadTabState();
}

class _EqxLaunchpadTabState extends State<EqxLaunchpadTab> {
  int _tab = 0; // 0: Launches, 1: Create Token
  bool _fixedSupply = true;
  bool _autoDexMigrate = true;
  bool _deploying = false;
  bool _nodeOnline = false;

  final TextEditingController _nameCtrl = TextEditingController();
  final TextEditingController _tickerCtrl = TextEditingController();
  final TextEditingController _supplyCtrl =
      TextEditingController(text: '1000000');

  List<_LaunchToken> _tokens = [];

  @override
  void initState() {
    super.initState();
    NetworkController.instance.addListener(_onNetworkChanged);
    if (NetworkController.instance.backgroundPollingEnabled) {
      _syncFromNode();
    }
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _nameCtrl.dispose();
    _tickerCtrl.dispose();
    _supplyCtrl.dispose();
    super.dispose();
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    setState(() {
      _nodeOnline = false;
      _tokens = [];
    });
    if (NetworkController.instance.backgroundPollingEnabled) {
      _syncFromNode();
    }
  }

  Future<void> _syncFromNode() async {
    final config = NetworkController.instance.config;
    final requestEpoch = NetworkController.instance.cacheEpoch;
    try {
      final res = await http
          .post(
            Uri.parse(config.rpcUrl),
            headers: const {'Content-Type': 'application/json'},
            body: jsonEncode({
              'jsonrpc': '2.0',
              'id': 1,
              'method': 'eqx_listTokens',
              'params': <String, dynamic>{},
            }),
          )
          .timeout(const Duration(seconds: 8));

      if (res.statusCode != 200) {
        throw StateError('Node returned HTTP ${res.statusCode}.');
      }
      final decoded = jsonDecode(res.body);
      if (decoded is! Map<String, dynamic> ||
          decoded.containsKey('error') ||
          !decoded.containsKey('result')) {
        throw const FormatException('Invalid token-list RPC response.');
      }
      final result = decoded['result'];
      final list = result is List
          ? result
          : result is Map<String, dynamic> && result['tokens'] is List
              ? result['tokens'] as List
              : null;
      if (list == null) {
        throw const FormatException('Token-list result is malformed.');
      }

      final parsed = list.map((item) {
        if (item is! Map<String, dynamic>) {
          throw const FormatException('Token entry is malformed.');
        }
        final assetId = item['asset_id'];
        final name = item['name'];
        final ticker = item['ticker'];
        final supply = item['total_supply'];
        if (assetId is! String ||
            assetId.trim().isEmpty ||
            name is! String ||
            name.trim().isEmpty ||
            ticker is! String ||
            ticker.trim().isEmpty ||
            supply == null ||
            supply.toString().trim().isEmpty) {
          throw const FormatException('Token entry is missing required data.');
        }
        return _LaunchToken(
          assetId: assetId,
          name: name,
          ticker: ticker,
          supply: supply.toString(),
        );
      }).toList();

      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
      setState(() {
        _nodeOnline = true;
        _tokens = parsed;
      });
    } catch (e) {
      debugPrint('Launchpad RPC error: $e');
      if (mounted) {
        setState(() {
          _nodeOnline = false;
          _tokens = [];
        });
      }
    }
  }

  Future<void> _deployToken() async {
    final name = _nameCtrl.text.trim();
    final ticker = _tickerCtrl.text.trim().toUpperCase();
    final supply = _supplyCtrl.text.trim().replaceAll(',', '');
    if (name.isEmpty || ticker.isEmpty || supply.isEmpty) {
      _toast('Please fill Token Name, Ticker & Supply', err: true);
      return;
    }

    setState(() => _deploying = true);
    final config = NetworkController.instance.config;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addrs =
          await EqxMultiChainVault.deriveAddresses(seed, networkConfig: config);
      final creator = addrs.eqxAddress;

      final res = await http
          .post(
            Uri.parse(config.rpcUrl),
            headers: const {'Content-Type': 'application/json'},
            body: jsonEncode({
              'jsonrpc': '2.0',
              'id': DateTime.now().millisecondsSinceEpoch,
              'method': 'eqx_deployToken',
              'params': {
                'creator': creator,
                'name': name,
                'ticker': ticker,
                'decimals': 6,
                'total_supply': supply,
                'nonce': DateTime.now().millisecondsSinceEpoch,
                'chain_id': config.chainId,
                'address_prefix': config.addressPrefix,
              },
            }),
          )
          .timeout(const Duration(seconds: 8));

      if (res.statusCode != 200) {
        throw StateError('Node returned HTTP ${res.statusCode}.');
      }
      final decoded = jsonDecode(res.body);
      if (decoded is! Map<String, dynamic> ||
          decoded.containsKey('error') ||
          decoded['result'] is! Map<String, dynamic>) {
        throw const FormatException('Invalid token deployment RPC response.');
      }
      final result = decoded['result'] as Map<String, dynamic>;
      if (result['ok'] != true ||
          result['asset_id'] is! String ||
          (result['asset_id'] as String).trim().isEmpty) {
        throw StateError(result['error']?.toString() ?? 'Node rejected token.');
      }
      final assetId = result['asset_id'] as String;
      HapticFeedback.mediumImpact();
      if (!mounted) return;
      setState(() {
        _nodeOnline = true;
        _deploying = false;
        _tab = 0;
        _nameCtrl.clear();
        _tickerCtrl.clear();
      });
      await _syncFromNode();
      _toast('Deployed $ticker on Equinox L1 ($assetId)');
    } catch (e) {
      debugPrint('[EqxLaunchpad] _deployToken error: $e');
      if (mounted) {
        setState(() {
          _nodeOnline = false;
          _deploying = false;
        });
        _toast('Deploy failed: $e. No live token was added.', err: true);
      }
    }
  }

  void _toast(String msg, {bool err = false}) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        behavior: SnackBarBehavior.floating,
        backgroundColor: err ? const Color(0xFFF43F5E) : palette.primary,
        content: Text(
          msg,
          style: TextStyle(
            color: err ? Colors.white : palette.onPrimary,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final isTouch = MediaQuery.sizeOf(context).width < 900;
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        final statusCol =
            _nodeOnline ? palette.primary : const Color(0xFFF5B731);

        return FTheme(
          data: buildEqxForuiTheme(palette, touch: isTouch),
          child: ColoredBox(
            color: palette.background,
            child: Stack(
              children: [
                // Subtle Obsidian Terminal Ambient Glow
                Positioned(
                  top: -120,
                  right: -60,
                  child: IgnorePointer(
                    child: Container(
                      width: 340,
                      height: 260,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        gradient: RadialGradient(
                          colors: [
                            palette.primary.withValues(alpha: 0.11),
                            Colors.transparent,
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                RefreshIndicator(
                  color: palette.primary,
                  backgroundColor: palette.surface,
                  onRefresh: _syncFromNode,
                  child: Center(
                    child: ConstrainedBox(
                      constraints: const BoxConstraints(maxWidth: 720),
                      child: ListView(
                        padding: const EdgeInsets.fromLTRB(20, 24, 20, 44),
                        children: [
                          const TestnetModeBanner(),
                          if (NetworkController.instance.config.isTestnet)
                            const SizedBox(height: 14),
                          // Pro Launchpad Header Card
                          ClipRRect(
                            borderRadius: BorderRadius.circular(20),
                            child: Container(
                              padding: const EdgeInsets.all(18),
                              decoration: eqxElevatedCardDecoration(
                                palette,
                                radius: 20,
                              ),
                              child: Row(
                                children: [
                                  Container(
                                    width: 44,
                                    height: 44,
                                    decoration: BoxDecoration(
                                      gradient: LinearGradient(
                                        begin: Alignment.topLeft,
                                        end: Alignment.bottomRight,
                                        colors: [
                                          palette.primary
                                              .withValues(alpha: 0.24),
                                          palette.primary
                                              .withValues(alpha: 0.06),
                                        ],
                                      ),
                                      borderRadius: BorderRadius.circular(13),
                                      border: Border.all(
                                        color: palette.primary
                                            .withValues(alpha: 0.45),
                                      ),
                                      boxShadow: [
                                        BoxShadow(
                                          color: palette.primary
                                              .withValues(alpha: 0.18),
                                          blurRadius: 12,
                                        ),
                                      ],
                                    ),
                                    child: Icon(
                                      Icons.rocket_launch_rounded,
                                      color: palette.primary,
                                      size: 22,
                                    ),
                                  ),
                                  const SizedBox(width: 14),
                                  const Expanded(
                                    child: Column(
                                      crossAxisAlignment:
                                          CrossAxisAlignment.start,
                                      children: [
                                        Text(
                                          'Equinox Launchpad',
                                          overflow: TextOverflow.ellipsis,
                                          maxLines: 1,
                                          style: TextStyle(
                                            color: Colors.white,
                                            fontSize: 19,
                                            fontWeight: FontWeight.w800,
                                            letterSpacing: -0.3,
                                          ),
                                        ),
                                        SizedBox(height: 2),
                                        Text(
                                          'Native UTXO Assets • Consensus Enforced',
                                          overflow: TextOverflow.ellipsis,
                                          maxLines: 1,
                                          style: TextStyle(
                                            color: Color(0xFF94A3B8),
                                            fontSize: 11.5,
                                            fontWeight: FontWeight.w500,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                  const SizedBox(width: 10),
                                  Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 10,
                                      vertical: 5.5,
                                    ),
                                    decoration: BoxDecoration(
                                      color: statusCol.withValues(alpha: 0.12),
                                      borderRadius: BorderRadius.circular(999),
                                      border: Border.all(
                                        color:
                                            statusCol.withValues(alpha: 0.38),
                                      ),
                                    ),
                                    child: Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        Container(
                                          width: 6,
                                          height: 6,
                                          decoration: BoxDecoration(
                                            color: statusCol,
                                            shape: BoxShape.circle,
                                            boxShadow: [
                                              BoxShadow(
                                                color: statusCol
                                                    .withValues(alpha: 0.7),
                                                blurRadius: 6,
                                              ),
                                            ],
                                          ),
                                        ),
                                        const SizedBox(width: 6),
                                        Text(
                                          _nodeOnline
                                              ? 'Node Live :${NetworkController.instance.rpcPort}'
                                              : 'Node Offline (${NetworkController.instance.chainId})',
                                          overflow: TextOverflow.ellipsis,
                                          maxLines: 1,
                                          style: TextStyle(
                                            color: statusCol,
                                            fontSize: 10.5,
                                            fontWeight: FontWeight.w700,
                                            fontFamily: 'monospace',
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ),
                          const SizedBox(height: 16),

                          // Obsidian Segmented Pill Switcher
                          Container(
                            padding: const EdgeInsets.all(4),
                            decoration: BoxDecoration(
                              color: palette.inputWell,
                              borderRadius: BorderRadius.circular(13),
                              border: Border.all(color: palette.border),
                            ),
                            child: Row(
                              children: [
                                _segBtn(
                                  palette,
                                  'Live Launches',
                                  _tab == 0,
                                  () => setState(() => _tab = 0),
                                ),
                                const SizedBox(width: 4),
                                _segBtn(
                                  palette,
                                  'Create Token',
                                  _tab == 1,
                                  () => setState(() => _tab = 1),
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(height: 18),

                          if (_tab == 0)
                            if (_tokens.isEmpty)
                              Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 24,
                                  vertical: 34,
                                ),
                                decoration: eqxElevatedCardDecoration(
                                  palette,
                                  radius: 20,
                                ),
                                child: Column(
                                  children: [
                                    Container(
                                      width: 52,
                                      height: 52,
                                      decoration: BoxDecoration(
                                        gradient: LinearGradient(
                                          begin: Alignment.topLeft,
                                          end: Alignment.bottomRight,
                                          colors: [
                                            statusCol.withValues(alpha: 0.20),
                                            statusCol.withValues(alpha: 0.06),
                                          ],
                                        ),
                                        shape: BoxShape.circle,
                                        border: Border.all(
                                          color:
                                              statusCol.withValues(alpha: 0.42),
                                        ),
                                        boxShadow: [
                                          BoxShadow(
                                            color: statusCol.withValues(
                                              alpha: 0.16,
                                            ),
                                            blurRadius: 14,
                                          ),
                                        ],
                                      ),
                                      child: Icon(
                                        _nodeOnline
                                            ? Icons.rocket_launch_outlined
                                            : Icons.cloud_off_rounded,
                                        color: statusCol,
                                        size: 24,
                                      ),
                                    ),
                                    const SizedBox(height: 16),
                                    Text(
                                      _nodeOnline
                                          ? 'No Live Launches Yet'
                                          : 'Equinox Node Offline',
                                      textAlign: TextAlign.center,
                                      style: const TextStyle(
                                        color: Colors.white,
                                        fontSize: 16,
                                        fontWeight: FontWeight.w800,
                                        letterSpacing: -0.2,
                                      ),
                                    ),
                                    const SizedBox(height: 6),
                                    Text(
                                      _nodeOnline
                                          ? 'No consensus tokens have been deployed on this network yet. Switch to Create Token to launch the first asset.'
                                          : 'Unable to reach your local Equinox node RPC. Start or reconnect your node to browse live token launches.',
                                      textAlign: TextAlign.center,
                                      style: const TextStyle(
                                        color: ThemePalette.disabledText,
                                        fontSize: 12.5,
                                        height: 1.45,
                                        fontWeight: FontWeight.w500,
                                      ),
                                    ),
                                    const SizedBox(height: 18),
                                    FButton(
                                      variant: FButtonVariant.secondary,
                                      size: FButtonSizeVariant.sm,
                                      mainAxisSize: MainAxisSize.min,
                                      onPress: _syncFromNode,
                                      prefix: Icon(
                                        Icons.refresh_rounded,
                                        size: 15,
                                        color: palette.primary,
                                      ),
                                      child: Text(
                                        'Retry Node',
                                        style: TextStyle(
                                          color: palette.primary,
                                          fontWeight: FontWeight.w700,
                                        ),
                                      ),
                                    ),
                                  ],
                                ),
                              )
                            else
                              ..._tokens
                                  .map((t) => _buildLaunchCard(palette, t))
                          else
                            _buildCreateForm(palette),
                        ],
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _segBtn(
    ThemePalette palette,
    String label,
    bool active,
    VoidCallback onTap,
  ) {
    return Expanded(
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(10),
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 160),
          padding: const EdgeInsets.symmetric(vertical: 10),
          decoration: BoxDecoration(
            gradient: active
                ? LinearGradient(
                    begin: Alignment.topLeft,
                    end: Alignment.bottomRight,
                    colors: [
                      palette.primary.withValues(alpha: 0.22),
                      palette.primary.withValues(alpha: 0.08),
                    ],
                  )
                : null,
            borderRadius: BorderRadius.circular(10),
            border: active
                ? Border.all(
                    color: palette.primary.withValues(alpha: 0.45),
                  )
                : Border.all(color: Colors.transparent),
            boxShadow: active
                ? [
                    BoxShadow(
                      color: palette.primary.withValues(alpha: 0.16),
                      blurRadius: 12,
                    ),
                  ]
                : null,
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            overflow: TextOverflow.ellipsis,
            maxLines: 1,
            style: TextStyle(
              color: active ? palette.primary : ThemePalette.disabledText,
              fontWeight: FontWeight.w800,
              fontSize: 12.5,
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildLaunchCard(ThemePalette palette, _LaunchToken t) {
    final badgeText = t.ticker.substring(
      0,
      t.ticker.length > 3 ? 3 : t.ticker.length,
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: EqxHoverSurface(
        borderRadius: BorderRadius.circular(18),
        builder: (context, hovered) => Container(
          padding: const EdgeInsets.all(16),
          decoration: eqxElevatedCardDecoration(
            palette,
            radius: 18,
            hovered: hovered,
          ),
          child: Row(
            children: [
              Container(
                width: 42,
                height: 42,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: LinearGradient(
                    begin: Alignment.topLeft,
                    end: Alignment.bottomRight,
                    colors: [
                      const Color(0xFFF5B731).withValues(alpha: 0.24),
                      const Color(0xFFF5B731).withValues(alpha: 0.08),
                    ],
                  ),
                  border: Border.all(
                    color: const Color(0xFFF5B731).withValues(alpha: 0.45),
                  ),
                ),
                alignment: Alignment.center,
                child: Text(
                  badgeText,
                  style: const TextStyle(
                    color: Color(0xFFF5B731),
                    fontSize: 10.5,
                    fontWeight: FontWeight.w900,
                  ),
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      '${t.name} (${t.ticker})',
                      overflow: TextOverflow.ellipsis,
                      maxLines: 1,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      'Supply: ${t.supply} • ${t.assetId}',
                      overflow: TextOverflow.ellipsis,
                      maxLines: 1,
                      style: const TextStyle(
                        color: Color(0xFF94A3B8),
                        fontSize: 11,
                        fontFamily: 'monospace',
                        fontFeatures: [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 10, vertical: 4.5),
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.13),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: palette.primary.withValues(alpha: 0.35),
                  ),
                ),
                child: Text(
                  'Live on Equinox L1',
                  overflow: TextOverflow.ellipsis,
                  maxLines: 1,
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildCreateForm(ThemePalette palette) {
    return Container(
      padding: const EdgeInsets.all(22),
      decoration: eqxElevatedCardDecoration(palette, radius: 20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Text(
            'Deploy Native UTXO Token',
            style: TextStyle(
              color: Colors.white,
              fontSize: 16.5,
              fontWeight: FontWeight.w800,
              letterSpacing: -0.2,
            ),
          ),
          const SizedBox(height: 4),
          const Text(
            'Broadcasts eqx_deployToken directly to Equinox Rust Node',
            style: TextStyle(color: Color(0xFF94A3B8), fontSize: 11.5),
          ),
          const SizedBox(height: 18),
          _input(palette, _nameCtrl, 'Token Name', 'e.g. Equinox Gold'),
          const SizedBox(height: 12),
          _input(palette, _tickerCtrl, 'Ticker Symbol', 'e.g. EGD'),
          const SizedBox(height: 12),
          _input(
            palette,
            _supplyCtrl,
            'Total Fixed Supply',
            '1000000',
            number: true,
          ),
          const SizedBox(height: 14),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 2),
            decoration: BoxDecoration(
              color: palette.inputWell,
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: palette.border),
            ),
            child: Column(
              children: [
                Material(
                  color: Colors.transparent,
                  child: SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text(
                      'Fixed Supply (Minting Disabled Forever)',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    value: _fixedSupply,
                    activeThumbColor: palette.primary,
                    onChanged: (v) => setState(() => _fixedSupply = v),
                  ),
                ),
                Divider(height: 1, color: palette.border),
                Material(
                  color: Colors.transparent,
                  child: SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text(
                      'Auto-Migrate to Equinox AMM DEX',
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    value: _autoDexMigrate,
                    activeThumbColor: palette.primary,
                    onChanged: (v) => setState(() => _autoDexMigrate = v),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 18),
          EqxHoverSurface(
            borderRadius: BorderRadius.circular(13),
            onTap: _deploying ? null : _deployToken,
            builder: (context, hovered) => Container(
              padding: const EdgeInsets.symmetric(vertical: 14),
              decoration: eqxPrimaryGradientDecoration(
                palette,
                borderRadius: BorderRadius.circular(13),
                hovered: hovered,
                disabled: _deploying,
              ),
              alignment: Alignment.center,
              child: _deploying
                  ? const SizedBox(
                      width: 18,
                      height: 18,
                      child: CircularProgressIndicator(
                        strokeWidth: 2.2,
                        color: ThemePalette.disabledText,
                      ),
                    )
                  : Text(
                      'Deploy Live on Equinox Node',
                      style: TextStyle(
                        color: palette.onPrimary,
                        fontWeight: FontWeight.w800,
                        fontSize: 14,
                      ),
                    ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _input(
    ThemePalette palette,
    TextEditingController ctrl,
    String label,
    String hint, {
    bool number = false,
  }) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          label,
          style: const TextStyle(
            color: Color(0xFF94A3B8),
            fontSize: 11,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 6),
        TextField(
          controller: ctrl,
          keyboardType: number ? TextInputType.number : TextInputType.text,
          style: TextStyle(
            color: Colors.white,
            fontSize: 14,
            fontFamily: number ? 'monospace' : null,
            fontFeatures: number ? const [FontFeature.tabularFigures()] : null,
          ),
          decoration: InputDecoration(
            hintText: hint,
            hintStyle: const TextStyle(color: Color(0xFF64748B), fontSize: 13),
            filled: true,
            fillColor: palette.inputWell,
            contentPadding:
                const EdgeInsets.symmetric(horizontal: 14, vertical: 13),
            enabledBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(12),
              borderSide: BorderSide(color: palette.border),
            ),
            focusedBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(12),
              borderSide: BorderSide(color: palette.primary, width: 1.5),
            ),
          ),
        ),
      ],
    );
  }
}
