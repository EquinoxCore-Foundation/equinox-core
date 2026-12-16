import 'dart:async';
import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:forui/forui.dart';
import 'package:http/http.dart' as http;
import 'eqx_multichain_vault.dart';
import 'services/equinox_launchpad_service.dart';
import 'services/equinox_rpc_service.dart';
import 'services/network_controller.dart';
import 'services/theme_controller.dart';
import 'widgets/launchpad/launch_campaign_sheet.dart';
import 'widgets/launchpad/launch_token_modal.dart';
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
  const EqxLaunchpadTab({
    super.key,
    this.launchpadService,
    this.initialUserAddress,
  });

  final EquinoxLaunchpadService? launchpadService;
  final String? initialUserAddress;

  @override
  State<EqxLaunchpadTab> createState() => _EqxLaunchpadTabState();
}

class _EqxLaunchpadTabState extends State<EqxLaunchpadTab> {
  int _tab = 0; // 0: Live Launches, 1: Fair Launch, 2: Deploy Token
  bool _fixedSupply = true;
  bool _autoDexMigrate = true;
  bool _deploying = false;
  bool _creatingLaunch = false;
  bool _nodeOnline = false;
  int _lastNetworkEpoch = NetworkController.instance.cacheEpoch;

  // Fair Launchpad creation state
  String _launchMode = 'custom_fair_auction';
  String _quoteAsset = 'tEQX';
  String _statusFilter = 'ALL';
  String _userAddress = '';
  LaunchpadSnapshot? _launchSnapshot;

  final TextEditingController _nameCtrl = TextEditingController();
  final TextEditingController _tickerCtrl = TextEditingController();
  final TextEditingController _supplyCtrl =
      TextEditingController(text: '1000000');

  final TextEditingController _launchNameCtrl = TextEditingController();
  final TextEditingController _launchSymbolCtrl = TextEditingController();
  final TextEditingController _launchSupplyCtrl =
      TextEditingController(text: '1000000');
  final TextEditingController _launchSoftCapCtrl =
      TextEditingController(text: '100');
  final TextEditingController _launchHardCapCtrl =
      TextEditingController(text: '500');
  final TextEditingController _launchMaxBuyCtrl =
      TextEditingController(text: '150');
  final TextEditingController _launchLpLockCtrl =
      TextEditingController(text: '250');
  final TextEditingController _launchDurationHoursCtrl =
      TextEditingController(text: '24');
  final TextEditingController _launchVestingDaysCtrl =
      TextEditingController(text: '30');
  final TextEditingController _launchInitialLiqCtrl =
      TextEditingController(text: '250');
  final TextEditingController _launchCreatorFeeCtrl =
      TextEditingController(text: '');
  final TextEditingController _launchBuilderFeeCtrl =
      TextEditingController(text: '');

  List<_LaunchToken> _tokens = [];

  EquinoxLaunchpadService get _launchpad =>
      widget.launchpadService ??
      EquinoxLaunchpadService(
        EquinoxRpcService(networkConfig: NetworkController.instance.config),
      );

  @override
  void initState() {
    super.initState();
    _userAddress = widget.initialUserAddress?.trim() ?? '';
    NetworkController.instance.addListener(_onNetworkChanged);
    if (NetworkController.instance.backgroundPollingEnabled ||
        widget.launchpadService != null) {
      unawaited(_bootstrap());
    }
  }

  @override
  void dispose() {
    NetworkController.instance.removeListener(_onNetworkChanged);
    _nameCtrl.dispose();
    _tickerCtrl.dispose();
    _supplyCtrl.dispose();
    _launchNameCtrl.dispose();
    _launchSymbolCtrl.dispose();
    _launchSupplyCtrl.dispose();
    _launchSoftCapCtrl.dispose();
    _launchHardCapCtrl.dispose();
    _launchMaxBuyCtrl.dispose();
    _launchLpLockCtrl.dispose();
    _launchDurationHoursCtrl.dispose();
    _launchVestingDaysCtrl.dispose();
    _launchInitialLiqCtrl.dispose();
    _launchCreatorFeeCtrl.dispose();
    _launchBuilderFeeCtrl.dispose();
    super.dispose();
  }

  Future<void> _bootstrap() async {
    await _resolveUserAddress();
    await _syncFromNode();
  }

  Future<void> _resolveUserAddress() async {
    if (widget.initialUserAddress != null &&
        widget.initialUserAddress!.trim().isNotEmpty) {
      _userAddress = widget.initialUserAddress!.trim();
      return;
    }
    if (!EqxMultiChainVault.isUnlocked) return;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
        seed,
        networkConfig: NetworkController.instance.config,
      );
      if (mounted) setState(() => _userAddress = kp.address);
    } catch (_) {}
  }

  void _onNetworkChanged() {
    if (!mounted) return;
    final controller = NetworkController.instance;
    if (controller.cacheEpoch == _lastNetworkEpoch) {
      setState(() {
        if (controller.nodeOnline) {
          _nodeOnline = true;
        }
      });
      return;
    }
    _lastNetworkEpoch = controller.cacheEpoch;
    setState(() {
      _nodeOnline = controller.nodeOnline;
      _tokens = [];
      _launchSnapshot = null;
    });
    if (controller.backgroundPollingEnabled ||
        widget.launchpadService != null) {
      unawaited(_bootstrap());
    }
  }

  Future<void> _syncFromNode() async {
    final controller = NetworkController.instance;
    final config = controller.config;
    final requestEpoch = controller.cacheEpoch;
    final bool healthOk;
    if (widget.launchpadService != null) {
      healthOk = true;
    } else {
      healthOk = await controller.refreshNodeHealth();
    }
    if (!mounted || requestEpoch != controller.cacheEpoch) {
      return;
    }

    var nodeLive = healthOk || controller.nodeOnline;
    var parsed = <_LaunchToken>[];
    LaunchpadSnapshot? snap;

    if (config.isTestnet || widget.launchpadService != null) {
      try {
        snap = await _launchpad.getLaunches(
          status: _statusFilter == 'ALL' ? null : _statusFilter,
        );
        nodeLive = true;
      } catch (e) {
        debugPrint('Launchpad eqx_getLaunches error: $e');
      }
    }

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
          .timeout(NetworkController.defaultRpcRequestTimeout);

      if (res.statusCode == 200) {
        final decoded = jsonDecode(res.body);
        if (decoded is Map<String, dynamic> &&
            !decoded.containsKey('error') &&
            decoded.containsKey('result')) {
          final result = decoded['result'];
          final list = result is List
              ? result
              : result is Map<String, dynamic> && result['tokens'] is List
                  ? result['tokens'] as List
                  : null;
          if (list != null) {
            nodeLive = true;
            parsed = list
                .whereType<Map<String, dynamic>>()
                .where((item) =>
                    item['asset_id'] is String &&
                    (item['asset_id'] as String).trim().isNotEmpty &&
                    item['name'] is String &&
                    (item['name'] as String).trim().isNotEmpty &&
                    item['ticker'] is String &&
                    (item['ticker'] as String).trim().isNotEmpty &&
                    item['total_supply'] != null &&
                    item['total_supply'].toString().trim().isNotEmpty)
                .map((item) => _LaunchToken(
                      assetId: item['asset_id'] as String,
                      name: item['name'] as String,
                      ticker: item['ticker'] as String,
                      supply: item['total_supply'].toString(),
                    ))
                .toList();
          }
        }
      }
    } catch (e) {
      debugPrint('Launchpad optional eqx_listTokens error: $e');
    }

    if (!mounted || requestEpoch != controller.cacheEpoch) {
      return;
    }
    setState(() {
      _nodeOnline = nodeLive;
      _tokens = parsed;
      _launchSnapshot = snap;
    });
  }

  Future<void> _createFairLaunch() async {
    final name = _launchNameCtrl.text.trim();
    final symbol = _launchSymbolCtrl.text.trim().toUpperCase();
    if (name.isEmpty || symbol.isEmpty) {
      _toast('Please enter Launch Name and Symbol', err: true);
      return;
    }

    setState(() => _creatingLaunch = true);
    try {
      await _resolveUserAddress();
      if (_userAddress.trim().isEmpty) {
        throw StateError('Unlock your wallet vault before creating a launch.');
      }
      final totalSupply = EquinoxLaunchpadService.decimalToAtomic(
        _launchSupplyCtrl.text,
      );
      final lpLockBlocks =
          int.tryParse(_launchLpLockCtrl.text.trim()) ?? 100;

      if (_launchMode == 'instant_community') {
        final initialLiq = EquinoxLaunchpadService.decimalToAtomic(
          _launchInitialLiqCtrl.text,
        );
        final creatorBps =
            int.tryParse(_launchCreatorFeeCtrl.text.trim()) ?? 0;
        final builderBps =
            int.tryParse(_launchBuilderFeeCtrl.text.trim()) ?? 0;
        final created = await _launchpad.createLaunch(
          mode: 'instant_community',
          quoteAsset: _quoteAsset,
          name: name,
          symbol: symbol,
          creator: _userAddress,
          totalSupplyAtomic: totalSupply,
          lpAllocationAtomic: totalSupply,
          lpLockBlocks: lpLockBlocks,
          creatorFeeBps: creatorBps,
          builderFeeBps: builderBps,
          initialEqxLiquidityAtomic: initialLiq,
        );
        NetworkController.instance.notifyBalanceUpdated();
        if (!mounted) return;
        setState(() {
          _creatingLaunch = false;
          _tab = 0;
          _launchNameCtrl.clear();
          _launchSymbolCtrl.clear();
        });
        await _syncFromNode();
        _toast(
          'Launched ${created.symbol} & seeded DEX pool ${created.poolId ?? ""}',
        );
      } else {
        final saleAlloc = (totalSupply * BigInt.from(70)) ~/ BigInt.from(100);
        final lpAlloc = totalSupply - saleAlloc;
        final softCap = EquinoxLaunchpadService.decimalToAtomic(
          _launchSoftCapCtrl.text,
        );
        final hardCap = EquinoxLaunchpadService.decimalToAtomic(
          _launchHardCapCtrl.text,
        );
        final maxBuy = EquinoxLaunchpadService.decimalToAtomic(
          _launchMaxBuyCtrl.text,
        );
        final hours =
            int.tryParse(_launchDurationHoursCtrl.text.trim()) ?? 24;
        final vestingDays =
            (int.tryParse(_launchVestingDaysCtrl.text.trim()) ?? 30)
                .clamp(30, 3650);
        final created = await _launchpad.createLaunch(
          mode: 'custom_fair_auction',
          quoteAsset: _quoteAsset,
          name: name,
          symbol: symbol,
          creator: _userAddress,
          totalSupplyAtomic: totalSupply,
          saleAllocationAtomic: saleAlloc,
          lpAllocationAtomic: lpAlloc,
          softCapAtomic: softCap,
          hardCapAtomic: hardCap,
          maxBuyCapAtomic: maxBuy,
          lpLockBlocks: lpLockBlocks,
          durationSecs: hours * 3600,
          vestingLockSecs: vestingDays * 86400,
        );
        NetworkController.instance.notifyBalanceUpdated();
        if (!mounted) return;
        setState(() {
          _creatingLaunch = false;
          _tab = 0;
          _launchNameCtrl.clear();
          _launchSymbolCtrl.clear();
        });
        await _syncFromNode();
        _toast('Created Fair Auction ${created.symbol} (${created.launchId})');
      }
    } catch (e) {
      if (mounted) {
        setState(() => _creatingLaunch = false);
        _toast('Create launch failed: $e', err: true);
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
    final requestEpoch = NetworkController.instance.cacheEpoch;
    try {
      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final kp = await EqxMultiChainVault.deriveEqxSigningKeyPair(
        seed,
        networkConfig: config,
      );
      final result = await EquinoxRpcService(networkConfig: config).deployToken(
        creator: kp.address,
        name: name,
        ticker: ticker,
        decimals: 6,
        totalSupply: supply,
        signingSeed32: kp.seed32,
      );
      if (result['ok'] != true ||
          result['asset_id'] is! String ||
          (result['asset_id'] as String).trim().isEmpty) {
        throw StateError(result['error']?.toString() ?? 'Node rejected token.');
      }
      final assetId = result['asset_id'] as String;
      HapticFeedback.mediumImpact();
      if (!mounted || requestEpoch != NetworkController.instance.cacheEpoch) {
        return;
      }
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
          if (requestEpoch == NetworkController.instance.cacheEpoch) {
            _nodeOnline = false;
          }
          _deploying = false;
        });
        _toast('Deploy failed: $e. No live token was added.', err: true);
      }
    }
  }

  void _openLaunchTokenModal(bool isTestnet) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => LaunchTokenModal(
        palette: palette,
        service: _launchpad,
        creatorAddress: _userAddress,
        isTestnet: isTestnet,
        onLaunched: (created) async {
          if (mounted) setState(() => _tab = 0);
          await _syncFromNode();
          if (mounted) {
            _toast(
              'Launched ${created.name} (${created.symbol}) on Testnet 9333',
            );
          }
        },
      ),
    );
  }

  void _openCampaignSheet(LaunchpadCampaign campaign) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => LaunchCampaignSheet(
        palette: palette,
        service: _launchpad,
        initialCampaign: campaign,
        userAddress: _userAddress,
        onUpdated: _syncFromNode,
      ),
    );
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
        final netCtrl = NetworkController.instance;
        final isLive = _nodeOnline || netCtrl.nodeOnline;
        final isTestnet = netCtrl.config.isTestnet ||
            widget.launchpadService != null;
        final statusCol =
            isLive ? const Color(0xFF10B981) : const Color(0xFFF5B731);

        return FTheme(
          data: buildEqxForuiTheme(palette, touch: isTouch),
          child: ColoredBox(
            color: palette.background,
            child: Stack(
              children: [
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
                          if (netCtrl.config.isTestnet)
                            const SizedBox(height: 14),
                          _buildHeaderCard(palette, netCtrl, isLive, statusCol),
                          const SizedBox(height: 12),
                          SizedBox(
                            width: double.infinity,
                            child: ElevatedButton.icon(
                              key: const ValueKey('launch-a-token-btn'),
                              onPressed: () => _openLaunchTokenModal(isTestnet),
                              icon: const Icon(
                                Icons.rocket_launch_rounded,
                                size: 17,
                              ),
                              label: const Text('Launch a Token'),
                            ),
                          ),
                          const SizedBox(height: 12),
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
                                  'Fair Launch',
                                  _tab == 1,
                                  () => setState(() => _tab = 1),
                                ),
                                const SizedBox(width: 4),
                                _segBtn(
                                  palette,
                                  'Deploy Token',
                                  _tab == 2,
                                  () => setState(() => _tab = 2),
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(height: 18),
                          if (_tab == 0)
                            _buildLiveLaunchesTab(
                              palette,
                              netCtrl,
                              isLive,
                              isTestnet,
                              statusCol,
                            )
                          else if (_tab == 1)
                            _buildCreateFairLaunchForm(palette, isTestnet)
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

  Widget _buildHeaderCard(
    ThemePalette palette,
    NetworkController netCtrl,
    bool isLive,
    Color statusCol,
  ) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(20),
      child: Container(
        padding: const EdgeInsets.all(18),
        decoration: eqxElevatedCardDecoration(palette, radius: 20),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  width: 44,
                  height: 44,
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.topLeft,
                      end: Alignment.bottomRight,
                      colors: [
                        palette.primary.withValues(alpha: 0.24),
                        palette.primary.withValues(alpha: 0.06),
                      ],
                    ),
                    borderRadius: BorderRadius.circular(13),
                    border: Border.all(
                      color: palette.primary.withValues(alpha: 0.45),
                    ),
                    boxShadow: [
                      BoxShadow(
                        color: palette.primary.withValues(alpha: 0.18),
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
                    crossAxisAlignment: CrossAxisAlignment.start,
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
                        'Testnet Chain 9333 • Anti-Dump Fair Launch & AMM Auto-Seed',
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
                IconButton(
                  tooltip: 'Refresh launches',
                  onPressed: _syncFromNode,
                  icon: Icon(
                    Icons.refresh_rounded,
                    color: palette.primary,
                    size: 20,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Container(
              padding: const EdgeInsets.symmetric(
                horizontal: 10,
                vertical: 5.5,
              ),
              decoration: BoxDecoration(
                color: statusCol.withValues(alpha: 0.12),
                borderRadius: BorderRadius.circular(999),
                border: Border.all(color: statusCol.withValues(alpha: 0.38)),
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
                          color: statusCol.withValues(alpha: 0.7),
                          blurRadius: 6,
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 6),
                  Flexible(
                    child: Text(
                      isLive
                          ? (netCtrl.liveTipHeight != null
                              ? 'Online • Chain ${netCtrl.liveChainId ?? netCtrl.chainId} • #${netCtrl.liveTipHeight}'
                              : 'Node Live • Chain ${netCtrl.liveChainId ?? netCtrl.chainId}')
                          : 'Node Offline (${netCtrl.chainId})',
                      overflow: TextOverflow.ellipsis,
                      maxLines: 1,
                      style: TextStyle(
                        color: statusCol,
                        fontSize: 10.5,
                        fontWeight: FontWeight.w700,
                        fontFamily: 'monospace',
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildLiveLaunchesTab(
    ThemePalette palette,
    NetworkController netCtrl,
    bool isLive,
    bool isTestnet,
    Color statusCol,
  ) {
    final launches = _launchSnapshot?.launches ?? const <LaunchpadCampaign>[];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!isTestnet) ...[
          Container(
            padding: const EdgeInsets.all(16),
            decoration: eqxElevatedCardDecoration(palette, radius: 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  'Fair Launchpad is Live on Testnet (Chain ID 9333)',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 14,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                const SizedBox(height: 6),
                const Text(
                  'Switch your network to Equinox Testnet (9333) to create auctions, contribute tEQX/tUSDT, and auto-seed AMM pools.',
                  style: TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 12,
                  ),
                ),
                const SizedBox(height: 12),
                ElevatedButton(
                  onPressed: () =>
                      NetworkController.instance.switchNetwork(EquinoxNetwork.testnet),
                  child: const Text('Switch to Testnet (Chain 9333)'),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
        ] else ...[
          if (_launchSnapshot != null) ...[
            _buildKpiStrip(palette, _launchSnapshot!),
            const SizedBox(height: 12),
          ],
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                for (final f in const [
                  'ALL',
                  'ACTIVE',
                  'SUCCEEDED',
                  'FINALIZED',
                  'FAILED',
                ]) ...[
                  ChoiceChip(
                    label: Text(f),
                    selected: _statusFilter == f,
                    showCheckmark: false,
                    selectedColor: palette.primary.withValues(alpha: 0.18),
                    backgroundColor: palette.inputWell,
                    labelStyle: TextStyle(
                      color: _statusFilter == f
                          ? palette.primary
                          : Colors.white70,
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                    ),
                    side: BorderSide(
                      color: _statusFilter == f
                          ? palette.primary
                          : palette.border,
                    ),
                    onSelected: (_) {
                      setState(() => _statusFilter = f);
                      unawaited(_syncFromNode());
                    },
                  ),
                  const SizedBox(width: 8),
                ],
              ],
            ),
          ),
          const SizedBox(height: 14),
        ],
        if (launches.isNotEmpty) ...[
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                const Text(
                  'Active Launches',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 15,
                    fontWeight: FontWeight.w800,
                  ),
                ),
                Text(
                  '${launches.length} campaigns',
                  style: const TextStyle(
                    color: ThemePalette.disabledText,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ],
            ),
          ),
          LayoutBuilder(
            builder: (context, constraints) {
              final twoCols = constraints.maxWidth >= 540;
              if (!twoCols) {
                return Column(
                  children: [
                    for (final campaign in launches)
                      _buildCampaignCard(palette, campaign),
                  ],
                );
              }
              final rows = <Widget>[];
              for (var i = 0; i < launches.length; i += 2) {
                rows.add(
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(
                        child: _buildCampaignCard(palette, launches[i]),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: (i + 1 < launches.length)
                            ? _buildCampaignCard(palette, launches[i + 1])
                            : const SizedBox.shrink(),
                      ),
                    ],
                  ),
                );
              }
              return Column(children: rows);
            },
          ),
          if (_tokens.isNotEmpty) const SizedBox(height: 8),
        ],
        if (_tokens.isNotEmpty) ...[
          const Padding(
            padding: EdgeInsets.only(bottom: 10),
            child: Text(
              'Deployed Native UTXO Tokens',
              style: TextStyle(
                color: Colors.white70,
                fontSize: 13,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
          ..._tokens.map((t) => _buildLaunchCard(palette, t)),
        ] else if (launches.isEmpty)
          _buildEmptyStateCard(palette, netCtrl, isLive, statusCol),
      ],
    );
  }

  Widget _buildKpiStrip(ThemePalette palette, LaunchpadSnapshot snap) {
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: eqxElevatedCardDecoration(palette, radius: 18),
      child: Row(
        children: [
          _kpiTile('Launches', '${snap.count}', Colors.white),
          _kpiTile('Active', '${snap.activeCount}', const Color(0xFF00E599)),
          _kpiTile(
            'Completed',
            '${snap.completedCount}',
            const Color(0xFF38BDF8),
          ),
          _kpiTile(
            'Raised tEQX',
            EquinoxLaunchpadService.formatAtomic(snap.totalRaisedTeqxAtomic),
            const Color(0xFFF5B731),
          ),
        ],
      ),
    );
  }

  Widget _kpiTile(String label, String value, Color color) {
    return Expanded(
      child: Column(
        children: [
          Text(
            value,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: color,
              fontSize: 14,
              fontWeight: FontWeight.w800,
              fontFamily: 'monospace',
            ),
          ),
          const SizedBox(height: 2),
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: ThemePalette.disabledText,
              fontSize: 10.5,
              fontWeight: FontWeight.w600,
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildCampaignCard(ThemePalette palette, LaunchpadCampaign c) {
    final statusColor = switch (c.status) {
      'ACTIVE' => const Color(0xFF00E599),
      'FINALIZED' => const Color(0xFF38BDF8),
      'SUCCEEDED' => const Color(0xFFF5B731),
      'FAILED' || 'CANCELLED' => const Color(0xFFF43F5E),
      _ => Colors.white70,
    };
    final modeLabel =
        c.isInstantCommunity ? 'Instant Launch' : 'Fair Auction';
    final modeColor =
        c.isInstantCommunity ? const Color(0xFF38BDF8) : palette.primary;
    final perWalletCapStr = c.maxBuyCapAtomic > BigInt.zero
        ? '${EquinoxLaunchpadService.formatAtomic(c.maxBuyCapAtomic)} ${c.quoteAsset}'
        : 'Unlimited';

    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Container(
        padding: const EdgeInsets.all(16),
        decoration: eqxElevatedCardDecoration(palette, radius: 18),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        c.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 15,
                          fontWeight: FontWeight.w800,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        '${c.symbol} • ${c.quoteAsset} • ${c.contributorCount} contributors',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: ThemePalette.disabledText,
                          fontSize: 11,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 6),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3.5,
                  ),
                  decoration: BoxDecoration(
                    color: statusColor.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(
                      color: statusColor.withValues(alpha: 0.45),
                    ),
                  ),
                  child: Text(
                    c.status,
                    style: TextStyle(
                      color: statusColor,
                      fontSize: 9.5,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  decoration: BoxDecoration(
                    color: modeColor.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(
                      color: modeColor.withValues(alpha: 0.42),
                    ),
                  ),
                  child: Text(
                    modeLabel,
                    style: TextStyle(
                      color: modeColor,
                      fontSize: 10,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ),
                _miniChip(palette, 'LP Lock ${c.lpLockBlocks} blks'),
                if (c.poolId != null && c.poolId!.isNotEmpty)
                  _miniChip(palette, 'Pool: ${c.poolId}'),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                Flexible(
                  child: Text(
                    'Raised ${EquinoxLaunchpadService.formatAtomic(c.totalRaisedAtomic)} / '
                    '${EquinoxLaunchpadService.formatAtomic(c.hardCapAtomic)} ${c.quoteAsset}',
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      color: Colors.white70,
                      fontSize: 11,
                      fontFamily: 'monospace',
                    ),
                  ),
                ),
                const SizedBox(width: 6),
                Text(
                  c.progressPercent,
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w800,
                    fontFamily: 'monospace',
                  ),
                ),
              ],
            ),
            const SizedBox(height: 6),
            ClipRRect(
              borderRadius: BorderRadius.circular(999),
              child: LinearProgressIndicator(
                value: c.progressFraction,
                minHeight: 6,
                backgroundColor: palette.inputWell,
                color: statusColor,
              ),
            ),
            const SizedBox(height: 10),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                const Flexible(
                  child: Text(
                    'Per-Wallet Cap',
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: ThemePalette.disabledText,
                      fontSize: 11,
                    ),
                  ),
                ),
                const SizedBox(width: 6),
                Flexible(
                  child: Text(
                    perWalletCapStr,
                    textAlign: TextAlign.right,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      color: Colors.white,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                      fontFamily: 'monospace',
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            SizedBox(
              width: double.infinity,
              child: ElevatedButton(
                onPressed: () => _openCampaignSheet(c),
                child: const Text('Participate'),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _miniChip(ThemePalette palette, String text) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: palette.inputWell,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: palette.border),
      ),
      child: Text(
        text,
        style: const TextStyle(
          color: Colors.white70,
          fontSize: 10,
          fontWeight: FontWeight.w600,
        ),
      ),
    );
  }

  Widget _buildEmptyStateCard(
    ThemePalette palette,
    NetworkController netCtrl,
    bool isLive,
    Color statusCol,
  ) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 34),
      decoration: eqxElevatedCardDecoration(palette, radius: 20),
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
              border: Border.all(color: statusCol.withValues(alpha: 0.42)),
              boxShadow: [
                BoxShadow(
                  color: statusCol.withValues(alpha: 0.16),
                  blurRadius: 14,
                ),
              ],
            ),
            child: Icon(
              isLive ? Icons.rocket_launch_outlined : Icons.cloud_off_rounded,
              color: statusCol,
              size: 24,
            ),
          ),
          const SizedBox(height: 16),
          Text(
            isLive ? 'No Live Launches Yet' : 'Equinox Node Offline',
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
            isLive
                ? 'No Fair Launchpad campaigns have been created on Testnet 9333 yet. Switch to Fair Launch or Deploy Token to launch the first asset.'
                : 'Unable to reach Equinox node RPC (${netCtrl.rpcUrl}). Start or check your RPC endpoint to browse live token launches.',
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
    );
  }

  Widget _buildCreateFairLaunchForm(ThemePalette palette, bool isTestnet) {
    final isInstant = _launchMode == 'instant_community';
    return Container(
      padding: const EdgeInsets.all(20),
      decoration: eqxElevatedCardDecoration(palette, radius: 20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Text(
            'Create Fair Launch (Testnet 9333)',
            style: TextStyle(
              color: Colors.white,
              fontSize: 16.5,
              fontWeight: FontWeight.w800,
            ),
          ),
          const SizedBox(height: 4),
          const Text(
            'Anti-Dump Fair Auction (30d vesting + auto DEX seed) or Instant Community LP Pool',
            style: TextStyle(color: Color(0xFF94A3B8), fontSize: 11.5),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              Expanded(
                child: ChoiceChip(
                  label: const Center(child: Text('Fair Auction')),
                  selected: !isInstant,
                  showCheckmark: false,
                  selectedColor: palette.primary.withValues(alpha: 0.18),
                  backgroundColor: palette.inputWell,
                  labelStyle: TextStyle(
                    color: !isInstant ? palette.primary : Colors.white70,
                    fontWeight: FontWeight.w700,
                  ),
                  side: BorderSide(
                    color: !isInstant ? palette.primary : palette.border,
                  ),
                  onSelected: (_) =>
                      setState(() => _launchMode = 'custom_fair_auction'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: ChoiceChip(
                  label: const Center(child: Text('Instant Community')),
                  selected: isInstant,
                  showCheckmark: false,
                  selectedColor: palette.primary.withValues(alpha: 0.18),
                  backgroundColor: palette.inputWell,
                  labelStyle: TextStyle(
                    color: isInstant ? palette.primary : Colors.white70,
                    fontWeight: FontWeight.w700,
                  ),
                  side: BorderSide(
                    color: isInstant ? palette.primary : palette.border,
                  ),
                  onSelected: (_) =>
                      setState(() => _launchMode = 'instant_community'),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              const Text(
                'Raise Asset:',
                style: TextStyle(color: Colors.white70, fontSize: 12),
              ),
              const SizedBox(width: 10),
              for (final q in const ['tEQX', 'tUSDT']) ...[
                ChoiceChip(
                  label: Text(q),
                  selected: _quoteAsset == q,
                  showCheckmark: false,
                  selectedColor: palette.primary.withValues(alpha: 0.18),
                  backgroundColor: palette.inputWell,
                  labelStyle: TextStyle(
                    color: _quoteAsset == q ? palette.primary : Colors.white70,
                    fontWeight: FontWeight.w700,
                  ),
                  side: BorderSide(
                    color: _quoteAsset == q ? palette.primary : palette.border,
                  ),
                  onSelected: (_) => setState(() => _quoteAsset = q),
                ),
                const SizedBox(width: 8),
              ],
            ],
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: _input(
                  palette,
                  _launchNameCtrl,
                  'Project Name',
                  'e.g. Equinox AI',
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: _input(
                  palette,
                  _launchSymbolCtrl,
                  'Symbol',
                  'e.g. EQAI',
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: _input(
                  palette,
                  _launchSupplyCtrl,
                  'Total Supply',
                  '1000000',
                  number: true,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: _input(
                  palette,
                  _launchLpLockCtrl,
                  'LP Lock (Blocks)',
                  '250',
                  number: true,
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          if (!isInstant) ...[
            Row(
              children: [
                Expanded(
                  child: _input(
                    palette,
                    _launchSoftCapCtrl,
                    'Soft Cap ($_quoteAsset)',
                    '100',
                    number: true,
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _input(
                    palette,
                    _launchHardCapCtrl,
                    'Hard Cap ($_quoteAsset)',
                    '500',
                    number: true,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: _input(
                    palette,
                    _launchMaxBuyCtrl,
                    'Anti-Whale Max Buy',
                    '150',
                    number: true,
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _input(
                    palette,
                    _launchDurationHoursCtrl,
                    'Duration (Hours)',
                    '24',
                    number: true,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            _input(
              palette,
              _launchVestingDaysCtrl,
              'Vesting Lock (Days, min 30)',
              '30',
              number: true,
            ),
          ] else ...[
            _input(
              palette,
              _launchInitialLiqCtrl,
              'Initial $_quoteAsset Liquidity',
              '250',
              number: true,
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: _input(
                    palette,
                    _launchCreatorFeeCtrl,
                    'Creator Fee (bps, opt)',
                    '0',
                    number: true,
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _input(
                    palette,
                    _launchBuilderFeeCtrl,
                    'Builder Fee (bps, opt)',
                    '0',
                    number: true,
                  ),
                ),
              ],
            ),
          ],
          const SizedBox(height: 16),
          ElevatedButton(
            onPressed: (!isTestnet || _creatingLaunch)
                ? null
                : _createFairLaunch,
            child: Text(
              _creatingLaunch
                  ? 'Creating on Testnet 9333...'
                  : isTestnet
                      ? 'Launch Live on Testnet (9333)'
                      : 'Switch to Testnet (9333) to Launch',
            ),
          ),
        ],
      ),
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
          padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 4),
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
              fontSize: 12,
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
