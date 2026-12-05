import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'eqx_auth_screen.dart';
import 'eqx_clean_merchant_tab.dart';
import 'eqx_clean_wallet_tab.dart';
import 'eqx_i18n.dart';
import 'eqx_launchpad_tab.dart';
import 'eqx_live_market.dart';
import 'eqx_swap_screen.dart';
import 'eqx_pos_pay_any_coin.dart';
import 'eqx_multichain_vault.dart';
import 'eqx_v2_rpc_sheet.dart';
import 'services/dapp_request_service.dart';
import 'services/biometric_service.dart';
import 'services/eqx_web_helper.dart';
import 'services/network_controller.dart';
import 'services/theme_controller.dart';
import 'widgets/network_switcher_pill.dart';

const _dappChainNames = <String, String>{
  '0x2475': 'Equinox Mainnet',
  '0x4b85': 'Equinox Testnet',
  '0x1': 'Ethereum',
  '0x38': 'BNB Smart Chain',
  '0x89': 'Polygon',
  '0xa': 'Optimism',
  '0x2105': 'Base',
  '0xa4b1': 'Arbitrum One',
  '0xa86a': 'Avalanche C-Chain',
};

ButtonStyle _primaryGradientButtonStyle(ThemePalette palette) {
  return ButtonStyle(
    backgroundColor: const WidgetStatePropertyAll(Colors.transparent),
    foregroundColor: WidgetStatePropertyAll(palette.onPrimary),
    overlayColor: WidgetStatePropertyAll(Colors.white.withValues(alpha: 0.12)),
    shape: const WidgetStatePropertyAll(
      RoundedRectangleBorder(
        borderRadius: BorderRadius.all(Radius.circular(14)),
      ),
    ),
    backgroundBuilder: (context, states, child) {
      final disabled = states.contains(WidgetState.disabled);
      return DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            colors: disabled
                ? [
                    palette.primary.withValues(alpha: 0.45),
                    palette.accent.withValues(alpha: 0.45),
                  ]
                : [palette.primary, palette.accent],
          ),
        ),
        child: child,
      );
    },
  );
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await ThemeController.initialize();
  await NetworkController.instance.initialize();
  runApp(const EquinoxSuperWalletApp());
}

class EquinoxSuperWalletApp extends StatelessWidget {
  const EquinoxSuperWalletApp({super.key});

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        final theme = ThemeData.dark().copyWith(
          primaryColor: palette.primary,
          scaffoldBackgroundColor: palette.background,
          canvasColor: palette.background,
          cardColor: palette.surface,
          dividerColor: palette.border,
          appBarTheme: AppBarTheme(
            backgroundColor: palette.background,
            foregroundColor: Colors.white,
            surfaceTintColor: Colors.transparent,
            elevation: 0,
          ),
          cardTheme: CardThemeData(
            color: palette.surface,
            surfaceTintColor: Colors.transparent,
            margin: EdgeInsets.zero,
            shape: RoundedRectangleBorder(
              borderRadius: const BorderRadius.all(Radius.circular(16)),
              side: BorderSide(color: palette.border),
            ),
          ),
          filledButtonTheme: FilledButtonThemeData(
            style: _primaryGradientButtonStyle(palette),
          ),
          elevatedButtonTheme: ElevatedButtonThemeData(
            style: _primaryGradientButtonStyle(palette),
          ),
          colorScheme: ColorScheme.dark(
            surface: palette.surface,
            primary: palette.primary,
            secondary: palette.accent,
            tertiary: palette.accent,
            onPrimary: palette.onPrimary,
          ),
          progressIndicatorTheme: ProgressIndicatorThemeData(
            color: palette.primary,
          ),
          switchTheme: SwitchThemeData(
            thumbColor: WidgetStatePropertyAll(palette.primary),
            trackColor:
                WidgetStatePropertyAll(palette.primary.withValues(alpha: 0.35)),
          ),
          splashFactory: InkSparkle.splashFactory,
        );
        return MaterialApp(
          title: 'Equinox Wallet',
          debugShowCheckedModeBanner: false,
          theme: theme,
          home: const _EqxRootGate(),
        );
      },
    );
  }
}

class _EqxRootGate extends StatefulWidget {
  const _EqxRootGate();

  @override
  State<_EqxRootGate> createState() => _EqxRootGateState();
}

class _EqxRootGateState extends State<_EqxRootGate> {
  bool _unlocked = false;
  bool _dappPromptHandled = false;
  String _vaultName = 'Main Vault';
  String _vaultAddress = '';

  void _onAuthenticated(String name, String address) {
    if (!EqxMultiChainVault.isUnlocked) return;
    setState(() {
      _vaultName = name;
      _vaultAddress = address;
      _unlocked = true;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      unawaited(_handleDappRequest());
    });
  }

  void _signOut() {
    EqxMultiChainVault.lockVault();
    setState(() {
      _unlocked = false;
    });
  }

  void _switchVault() {
    EqxMultiChainVault.lockVault();
    setState(() {
      _unlocked = false;
    });
  }

  Future<void> _handleDappRequest() async {
    final uri = Uri.base;
    if (_dappPromptHandled || uri.queryParameters['dappRequest'] != 'true') {
      return;
    }
    _dappPromptHandled = true;
    final requestId = uri.queryParameters['requestId'];
    if (requestId == null || requestId.isEmpty) return;

    DappWalletRequest? request;
    try {
      final pendingRequest =
          await DappRequestService.loadPendingRequest(requestId);
      if (pendingRequest == null) {
        throw StateError('This dApp request is no longer pending.');
      }
      request = pendingRequest;

      final seed = await EqxMultiChainVault.requireUnlockedSeed();
      final addresses = await EqxMultiChainVault.deriveAddresses(
        seed,
        networkConfig: NetworkController.instance.config,
      );
      final personalSign = pendingRequest.method == 'personal_sign'
          ? _parsePersonalSignRequest(pendingRequest)
          : null;
      final requestedChainId =
          pendingRequest.method == 'wallet_switchEthereumChain'
              ? _requestedChainId(pendingRequest)
              : null;
      if (requestedChainId != null &&
          !_dappChainNames.containsKey(requestedChainId)) {
        throw FormatException('Unsupported EVM network: $requestedChainId');
      }

      if (!mounted) return;
      final approved = await showDialog<bool>(
        context: context,
        barrierDismissible: false,
        builder: (_) => _DappApprovalDialog(
          request: pendingRequest,
          walletAddress: addresses.evmAddress,
          messageHex: personalSign?.messageHex,
          requestedAddress: personalSign?.address,
          requestedChainId: requestedChainId,
        ),
      );
      if (!mounted) return;
      if (approved != true) {
        await DappRequestService.respond(
          requestId: requestId,
          approved: false,
        );
        return;
      }

      dynamic result;
      String? chainId;
      switch (pendingRequest.method) {
        case 'eth_requestAccounts':
          result = [addresses.evmAddress];
          break;
        case 'personal_sign':
          final signingRequest = personalSign!;
          result = await EqxMultiChainVault.signEvmPersonalMessage(
            messageHex: signingRequest.messageHex,
            address: signingRequest.address,
          );
          break;
        case 'wallet_switchEthereumChain':
          chainId = requestedChainId!;
          if (EquinoxNetworkConfig.tryParseChainId(chainId) != null) {
            await NetworkController.instance.switchByChainId(chainId);
          }
          result = null;
          break;
        default:
          throw UnsupportedError('Unsupported dApp request.');
      }

      await DappRequestService.respond(
        requestId: requestId,
        approved: true,
        result: result,
        chainId: chainId,
      );
    } catch (error, stackTrace) {
      if (request != null) {
        try {
          await DappRequestService.respond(
            requestId: requestId,
            approved: false,
            error: {
              'code': error is FormatException ? -32602 : -32603,
              'message': error.toString(),
            },
          );
        } catch (responseError, responseStackTrace) {
          FlutterError.reportError(
            FlutterErrorDetails(
              exception: responseError,
              stack: responseStackTrace,
              library: 'dApp approval',
              context: ErrorDescription('while returning an error to the dApp'),
            ),
          );
        }
      }
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stackTrace,
          library: 'dApp approval',
          context: ErrorDescription('while handling a dApp wallet request'),
        ),
      );
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text('Could not complete the dApp request: $error'),
            backgroundColor: const Color(0xFFEF4444),
          ),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_unlocked) {
      return EqxAuthScreen(
        onAuthenticated: _onAuthenticated,
      );
    }
    return EquinoxCleanShell(
      vaultName: _vaultName,
      vaultAddress: _vaultAddress,
      onSignOut: _signOut,
      onSwitchVault: _switchVault,
    );
  }
}

({String messageHex, String address}) _parsePersonalSignRequest(
  DappWalletRequest request,
) {
  if (request.params.length != 2 ||
      request.params.any((param) => param is! String)) {
    throw const FormatException('personal_sign requires message and account.');
  }
  final first = request.params[0] as String;
  final second = request.params[1] as String;
  final addressPattern = RegExp(r'^0x[0-9a-fA-F]{40}$');
  final address = addressPattern.hasMatch(first) ? first : second;
  final messageHex = address == first ? second : first;
  if (!addressPattern.hasMatch(address) ||
      !RegExp(r'^0x(?:[0-9a-fA-F]{2}){0,4096}$').hasMatch(messageHex)) {
    throw const FormatException('Invalid personal_sign parameters.');
  }
  return (messageHex: messageHex, address: address);
}

String _requestedChainId(DappWalletRequest request) {
  if (request.params.length != 1 || request.params.first is! Map) {
    throw const FormatException('Invalid wallet_switchEthereumChain params.');
  }
  final chainId = (request.params.first as Map)['chainId'];
  if (chainId is! String) {
    throw const FormatException('The requested chain ID must be a string.');
  }
  return chainId.toLowerCase();
}

String _decodePersonalSignMessage(String messageHex) {
  final bytes = <int>[
    for (var index = 2; index < messageHex.length; index += 2)
      int.parse(messageHex.substring(index, index + 2), radix: 16),
  ];
  final decoded = utf8.decode(bytes, allowMalformed: true);
  if (decoded.runes.any(
    (rune) => rune < 0x20 && rune != 0x09 && rune != 0x0A && rune != 0x0D,
  )) {
    return 'This message contains non-printable data. Review the hex payload below.';
  }
  return decoded.isEmpty ? '(empty message)' : decoded;
}

class _DappApprovalDialog extends StatelessWidget {
  const _DappApprovalDialog({
    required this.request,
    required this.walletAddress,
    this.messageHex,
    this.requestedAddress,
    this.requestedChainId,
  });

  final DappWalletRequest request;
  final String walletAddress;
  final String? messageHex;
  final String? requestedAddress;
  final String? requestedChainId;

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    final isConnection = request.method == 'eth_requestAccounts';
    final isSigning = request.method == 'personal_sign';
    return AlertDialog(
      backgroundColor: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(20),
        side: BorderSide(color: palette.border),
      ),
      title: Text(
        isConnection
            ? 'Connect to Equinox?'
            : isSigning
                ? 'Sign message?'
                : 'Switch network?',
        style: const TextStyle(color: Colors.white, fontSize: 18),
      ),
      content: SizedBox(
        width: 420,
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              const Text(
                'Requesting site',
                style: TextStyle(color: Colors.white60, fontSize: 11),
              ),
              const SizedBox(height: 4),
              SelectableText(
                request.origin,
                style: TextStyle(
                  color: palette.primary,
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 14),
              Text(
                isConnection
                    ? 'This site wants to view your EVM account and request signatures.'
                    : isSigning
                        ? 'Only sign messages you understand and trust. Message signing can authorize actions on this site.'
                        : 'This site wants to switch the active EVM network.',
                style: const TextStyle(color: Colors.white70, fontSize: 12),
              ),
              const SizedBox(height: 12),
              const Text(
                'Wallet account',
                style: TextStyle(color: Colors.white60, fontSize: 11),
              ),
              const SizedBox(height: 4),
              SelectableText(
                walletAddress,
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 11,
                  fontFamily: 'monospace',
                ),
              ),
              if (isSigning && messageHex != null) ...[
                const SizedBox(height: 14),
                const Text(
                  'Message',
                  style: TextStyle(color: Colors.white60, fontSize: 11),
                ),
                const SizedBox(height: 4),
                SelectableText(
                  _decodePersonalSignMessage(messageHex!),
                  style: const TextStyle(color: Colors.white, fontSize: 12),
                ),
                const SizedBox(height: 10),
                const Text(
                  'Exact hex payload',
                  style: TextStyle(color: Colors.white60, fontSize: 11),
                ),
                const SizedBox(height: 4),
                SelectableText(
                  messageHex!,
                  style: const TextStyle(
                    color: Colors.white70,
                    fontSize: 10,
                    fontFamily: 'monospace',
                  ),
                ),
                if (requestedAddress != null) ...[
                  const SizedBox(height: 10),
                  Text(
                    'Requested signer: $requestedAddress',
                    style: const TextStyle(color: Colors.white60, fontSize: 10),
                  ),
                ],
              ],
              if (requestedChainId != null) ...[
                const SizedBox(height: 14),
                Text(
                  '${_dappChainNames[requestedChainId]} ($requestedChainId)',
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('Reject'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('Approve'),
        ),
      ],
    );
  }
}

class EquinoxCleanShell extends StatefulWidget {
  final String vaultName;
  final String vaultAddress;
  final VoidCallback onSignOut;
  final VoidCallback? onSwitchVault;
  final ValueChanged<bool>? onBiometricLockChanged;

  const EquinoxCleanShell({
    super.key,
    required this.vaultName,
    required this.vaultAddress,
    required this.onSignOut,
    this.onSwitchVault,
    this.onBiometricLockChanged,
  });

  @override
  State<EquinoxCleanShell> createState() => _EquinoxCleanShellState();
}

class _EquinoxCleanShellState extends State<EquinoxCleanShell> {
  int _index = 0;

  static const List<Widget> _pages = [
    EqxCleanWalletTab(),
    EqxSwapScreen(),
    EqxLiveMarketTab(),
    EqxLaunchpadTab(),
  ];

  void _openMerchantPos() {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: palette.background,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (ctx) => SizedBox(
        height: MediaQuery.of(ctx).size.height * 0.86,
        child: DefaultTabController(
          length: 2,
          child: Column(
            children: [
              const SizedBox(height: 10),
              Container(
                width: 42,
                height: 4,
                decoration: BoxDecoration(
                    color: Colors.white24,
                    borderRadius: BorderRadius.circular(4)),
              ),
              const Padding(
                padding: EdgeInsets.only(top: 12),
                child: Text(
                  'Merchant POS Terminal',
                  style: TextStyle(
                      color: Colors.white,
                      fontSize: 15,
                      fontWeight: FontWeight.w700),
                ),
              ),
              const SizedBox(height: 8),
              Container(
                margin: const EdgeInsets.symmetric(horizontal: 20),
                padding: const EdgeInsets.all(4),
                decoration: BoxDecoration(
                  color: palette.surface,
                  borderRadius: BorderRadius.circular(14),
                ),
                child: TabBar(
                  indicator: BoxDecoration(
                    gradient: LinearGradient(
                        colors: [palette.primary, palette.accent]),
                    borderRadius: BorderRadius.all(Radius.circular(10)),
                  ),
                  indicatorSize: TabBarIndicatorSize.tab,
                  labelColor: palette.onPrimary,
                  unselectedLabelColor: Color(0xFF9CA3AF),
                  labelStyle:
                      TextStyle(fontWeight: FontWeight.w700, fontSize: 12),
                  dividerColor: Colors.transparent,
                  tabs: [
                    Tab(text: 'Receive Crypto'),
                    Tab(text: 'Accept Any Coin'),
                  ],
                ),
              ),
              const Expanded(
                child: TabBarView(
                  children: [
                    EqxCleanMerchantTab(),
                    EqxMerchantPayQrSheet(),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  void _openAppearance() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => const _AppearanceSheet(),
    );
  }

  void _openSettings() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => _SettingsSheet(
        onBiometricLockChanged: widget.onBiometricLockChanged,
      ),
    );
  }

  void _openNetworkRpcConsole() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: const Color(0xFF0D1117),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(20)),
      ),
      builder: (_) => EqxV2UtilitySheet(
        initialEndpoint: NetworkController.instance.rpcUrl,
        initialTab: 2,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<String>(
      valueListenable: EqxI18n.localeNotifier,
      builder: (context, _, __) {
        final theme = Theme.of(context);
        final palette = ThemeController.paletteFor(ThemeController.currentSkin);
        return Scaffold(
          backgroundColor: theme.scaffoldBackgroundColor,
          appBar: AppBar(
            backgroundColor: theme.scaffoldBackgroundColor,
            surfaceTintColor: Colors.transparent,
            elevation: 0,
            toolbarHeight: 62,
            titleSpacing: 12,
            title: Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
              decoration: BoxDecoration(
                color: palette.surface,
                borderRadius: BorderRadius.circular(24),
                border: Border.all(color: Colors.white.withValues(alpha: 0.07)),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Container(
                    width: 24,
                    height: 24,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      gradient: LinearGradient(
                        colors: [palette.primary, palette.accent],
                        begin: Alignment.topLeft,
                        end: Alignment.bottomRight,
                      ),
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      'E',
                      style: TextStyle(
                        color: palette.onPrimary,
                        fontWeight: FontWeight.w900,
                        fontSize: 12,
                      ),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Flexible(
                    child: Text(
                      widget.vaultName,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  const SizedBox(width: 2),
                  const Icon(Icons.keyboard_arrow_down_rounded,
                      color: Colors.white54, size: 15),
                ],
              ),
            ),
            actions: [
              const Padding(
                padding: EdgeInsets.only(right: 6),
                child: Center(
                  child: NetworkSwitcherPill(compact: true),
                ),
              ),
              // Sleek Merchant POS corner pill
              Padding(
                padding: const EdgeInsets.only(right: 6),
                child: InkWell(
                  onTap: _openMerchantPos,
                  borderRadius: BorderRadius.circular(20),
                  child: Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 9, vertical: 7),
                    decoration: BoxDecoration(
                      color: palette.surface,
                      borderRadius: BorderRadius.circular(20),
                      border: Border.all(
                          color: Colors.white.withValues(alpha: 0.07)),
                    ),
                    child: Row(
                      children: [
                        Icon(Icons.storefront_rounded,
                            color: palette.primary, size: 14),
                        const SizedBox(width: 4),
                        const Text('POS',
                            style: TextStyle(
                                color: Colors.white,
                                fontSize: 11,
                                fontWeight: FontWeight.w700)),
                      ],
                    ),
                  ),
                ),
              ),
              // Compact Expand View icon button
              Padding(
                padding: const EdgeInsets.only(right: 6),
                child: Tooltip(
                  message: 'Expand View',
                  child: InkWell(
                    onTap: openFullTab,
                    borderRadius: BorderRadius.circular(18),
                    child: Container(
                      width: 34,
                      height: 34,
                      decoration: BoxDecoration(
                        color: palette.surface,
                        shape: BoxShape.circle,
                        border: Border.all(
                            color: Colors.white.withValues(alpha: 0.07)),
                      ),
                      child: const Icon(Icons.open_in_full_rounded,
                          color: Colors.white70, size: 15),
                    ),
                  ),
                ),
              ),
              PopupMenuButton<String>(
                tooltip: 'Account',
                color: palette.surface,
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(14),
                  side: BorderSide(color: palette.border),
                ),
                icon: Container(
                  width: 34,
                  height: 34,
                  decoration: BoxDecoration(
                    color: palette.surface,
                    shape: BoxShape.circle,
                    border:
                        Border.all(color: Colors.white.withValues(alpha: 0.07)),
                  ),
                  child: const Icon(Icons.person_outline_rounded,
                      color: Colors.white70, size: 17),
                ),
                onSelected: (val) {
                  if (val == 'signout') {
                    widget.onSignOut();
                  } else if (val == 'switch') {
                    if (widget.onSwitchVault != null) {
                      widget.onSwitchVault!();
                    } else {
                      widget.onSignOut();
                    }
                  } else if (val == 'appearance') {
                    _openAppearance();
                  } else if (val == 'network_rpc') {
                    _openNetworkRpcConsole();
                  } else if (val == 'settings') {
                    _openSettings();
                  }
                },
                itemBuilder: (_) => [
                  PopupMenuItem<String>(
                    enabled: false,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(widget.vaultName,
                            style: const TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.w600,
                                fontSize: 13)),
                        const SizedBox(height: 2),
                        Text('Self-Custody Vault',
                            style: TextStyle(
                                color: palette.primary, fontSize: 11)),
                      ],
                    ),
                  ),
                  const PopupMenuDivider(),
                  PopupMenuItem<String>(
                    value: 'network_rpc',
                    child: Row(
                      children: [
                        Icon(Icons.hub_outlined,
                            color: NetworkColors.forNetwork(
                              NetworkController.instance.activeNetwork,
                            ),
                            size: 18),
                        const SizedBox(width: 10),
                        const Text('Network & RPC Settings',
                            style:
                                TextStyle(color: Colors.white, fontSize: 13)),
                      ],
                    ),
                  ),
                  PopupMenuItem<String>(
                    value: 'appearance',
                    child: Row(
                      children: [
                        Icon(Icons.palette_outlined,
                            color: palette.primary, size: 18),
                        const SizedBox(width: 10),
                        const Text('Appearance / Theme',
                            style:
                                TextStyle(color: Colors.white, fontSize: 13)),
                      ],
                    ),
                  ),
                  PopupMenuItem<String>(
                    value: 'settings',
                    child: Row(
                      children: [
                        Icon(Icons.security_rounded,
                            color: palette.primary, size: 18),
                        const SizedBox(width: 10),
                        const Text('Settings',
                            style:
                                TextStyle(color: Colors.white, fontSize: 13)),
                      ],
                    ),
                  ),
                  const PopupMenuItem<String>(
                    value: 'switch',
                    child: Row(
                      children: [
                        Icon(Icons.switch_account_rounded,
                            color: Colors.white70, size: 18),
                        SizedBox(width: 10),
                        Text('Switch / Create Vault',
                            style:
                                TextStyle(color: Colors.white, fontSize: 13)),
                      ],
                    ),
                  ),
                  const PopupMenuItem<String>(
                    value: 'signout',
                    child: Row(
                      children: [
                        Icon(Icons.logout_rounded,
                            color: Color(0xFFFF5C5C), size: 18),
                        SizedBox(width: 10),
                        Text('Lock & Sign Out',
                            style: TextStyle(
                                color: Color(0xFFFF5C5C), fontSize: 13)),
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(width: 8),
            ],
          ),
          body: IndexedStack(index: _index, children: _pages),
          bottomNavigationBar: Container(
            decoration: BoxDecoration(
              color: palette.raisedSurface,
              border: Border(
                  top: BorderSide(color: Colors.white.withValues(alpha: 0.06))),
            ),
            child: BottomNavigationBar(
              currentIndex: _index,
              onTap: (i) => setState(() => _index = i),
              backgroundColor: Colors.transparent,
              elevation: 0,
              selectedItemColor: theme.colorScheme.primary,
              unselectedItemColor: const Color(0xFF6B7280),
              selectedFontSize: 11,
              unselectedFontSize: 11,
              type: BottomNavigationBarType.fixed,
              items: const [
                BottomNavigationBarItem(
                  icon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.account_balance_wallet_outlined,
                          size: 22)),
                  activeIcon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child:
                          Icon(Icons.account_balance_wallet_rounded, size: 22)),
                  label: 'Wallet',
                ),
                BottomNavigationBarItem(
                  icon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.swap_horiz_outlined, size: 22)),
                  activeIcon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.swap_horiz_rounded, size: 22)),
                  label: 'Swap',
                ),
                BottomNavigationBarItem(
                  icon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.candlestick_chart_outlined, size: 22)),
                  activeIcon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.candlestick_chart_rounded, size: 22)),
                  label: 'Markets',
                ),
                BottomNavigationBarItem(
                  icon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.rocket_launch_outlined, size: 22)),
                  activeIcon: Padding(
                      padding: EdgeInsets.only(bottom: 3),
                      child: Icon(Icons.rocket_launch_rounded, size: 22)),
                  label: 'Launchpad',
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _SettingsSheet extends StatefulWidget {
  const _SettingsSheet({this.onBiometricLockChanged});

  final ValueChanged<bool>? onBiometricLockChanged;

  @override
  State<_SettingsSheet> createState() => _SettingsSheetState();
}

class _SettingsSheetState extends State<_SettingsSheet> {
  bool _enabled = false;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _loadPreference();
  }

  Future<void> _loadPreference() async {
    try {
      final enabled = await BiometricService.isEnabled();
      if (mounted) setState(() => _enabled = enabled);
    } catch (error) {
      _showError('Could not load biometric security setting: $error');
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  Future<void> _setEnabled(bool enabled) async {
    setState(() => _loading = true);
    try {
      if (enabled) {
        final authenticated = await BiometricService.enable();
        if (!authenticated) return;
      } else {
        await BiometricService.disable();
      }
      if (!mounted) return;
      setState(() => _enabled = enabled);
      widget.onBiometricLockChanged?.call(enabled);
    } catch (error) {
      _showError('Could not update biometric security: $error');
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  Future<void> _viewRecoveryPhrase() async {
    if (!_enabled) {
      _showError(
          'Enable Biometric Security before viewing the recovery phrase.');
      return;
    }
    try {
      final authenticated = await BiometricService.authenticate(
        reason: 'Authenticate to view or export your recovery phrase.',
      );
      if (!authenticated) return;
      final phrase = await EqxMultiChainVault.loadUnlockedSeed();
      if (phrase == null || !EqxMultiChainVault.isValidMnemonic(phrase)) {
        throw StateError('No valid recovery phrase is stored on this device.');
      }
      if (!mounted) return;
      await showDialog<void>(
        context: context,
        builder: (dialogContext) => AlertDialog(
          title: const Text('12-Word Recovery Phrase'),
          content: SelectableText(phrase),
          actions: [
            TextButton(
              onPressed: () async {
                await Clipboard.setData(ClipboardData(text: phrase));
                if (!mounted || !dialogContext.mounted) return;
                Navigator.of(dialogContext).pop();
                ScaffoldMessenger.of(context).showSnackBar(
                  const SnackBar(content: Text('Recovery phrase copied.')),
                );
              },
              child: const Text('Copy / Export'),
            ),
            TextButton(
              onPressed: () => Navigator.of(dialogContext).pop(),
              child: const Text('Close'),
            ),
          ],
        ),
      );
    } catch (error) {
      _showError('Could not open recovery phrase: $error');
    }
  }

  void _showError(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(message),
        backgroundColor: const Color(0xFFEF4444),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    return Container(
      padding: const EdgeInsets.fromLTRB(20, 12, 20, 24),
      decoration: BoxDecoration(
        color: palette.background,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(26)),
        border: Border.all(color: palette.border),
      ),
      child: SafeArea(
        top: false,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Center(
              child: Container(
                width: 42,
                height: 4,
                decoration: BoxDecoration(
                  color: Colors.white24,
                  borderRadius: BorderRadius.circular(4),
                ),
              ),
            ),
            const SizedBox(height: 18),
            const Text(
              'Settings',
              style: TextStyle(
                color: Colors.white,
                fontSize: 18,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(height: 12),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: _enabled,
              onChanged: _loading ? null : _setEnabled,
              title: const Text(
                'Biometric Security',
                style: TextStyle(color: Colors.white),
              ),
              subtitle: const Text(
                'Fingerprint or Face ID, with device PIN/password fallback.',
                style: TextStyle(color: Colors.white60, fontSize: 12),
              ),
              secondary: Icon(Icons.fingerprint, color: palette.primary),
            ),
            if (_loading) const LinearProgressIndicator(),
            ListTile(
              contentPadding: EdgeInsets.zero,
              enabled: !_loading,
              leading: Icon(Icons.key_rounded, color: palette.primary),
              title: const Text(
                'View / Export Recovery Phrase',
                style: TextStyle(color: Colors.white),
              ),
              subtitle: const Text(
                'Requires Biometric Security and device authentication.',
                style: TextStyle(color: Colors.white60, fontSize: 12),
              ),
              onTap: _loading ? null : _viewRecoveryPhrase,
            ),
          ],
        ),
      ),
    );
  }
}

class _AppearanceSheet extends StatefulWidget {
  const _AppearanceSheet();

  @override
  State<_AppearanceSheet> createState() => _AppearanceSheetState();
}

class _AppearanceSheetState extends State<_AppearanceSheet> {
  Future<void> _selectSkin(PremiumSkin skin) async {
    try {
      await ThemeController.setSkin(skin);
    } catch (error) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Theme changed, but could not save it: $error'),
          backgroundColor: const Color(0xFFEF4444),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, selectedSkin, _) {
        final palette = ThemeController.paletteFor(selectedSkin);
        return Container(
          padding: const EdgeInsets.fromLTRB(20, 12, 20, 24),
          decoration: BoxDecoration(
            color: palette.background,
            borderRadius: const BorderRadius.vertical(top: Radius.circular(26)),
            border: Border.all(color: palette.border),
          ),
          child: SafeArea(
            top: false,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Center(
                  child: Container(
                    width: 42,
                    height: 4,
                    decoration: BoxDecoration(
                      color: Colors.white24,
                      borderRadius: BorderRadius.circular(4),
                    ),
                  ),
                ),
                const SizedBox(height: 18),
                const Text(
                  'Appearance / Theme',
                  style: TextStyle(
                    color: Colors.white,
                    fontSize: 18,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 5),
                const Text(
                  'Choose your wallet’s signature finish.',
                  style: TextStyle(color: Colors.white60, fontSize: 12),
                ),
                const SizedBox(height: 16),
                for (final skin in PremiumSkin.values) ...[
                  _ThemeChoice(
                    skin: skin,
                    selected: skin == selectedSkin,
                    onTap: () => _selectSkin(skin),
                  ),
                  if (skin != PremiumSkin.values.last)
                    const SizedBox(height: 10),
                ],
              ],
            ),
          ),
        );
      },
    );
  }
}

class _ThemeChoice extends StatelessWidget {
  const _ThemeChoice({
    required this.skin,
    required this.selected,
    required this.onTap,
  });

  final PremiumSkin skin;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(skin);
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(16),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(16),
        child: Ink(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 13),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(16),
            border: Border.all(
              color: selected ? palette.primary : palette.border,
              width: selected ? 1.5 : 1,
            ),
          ),
          child: Row(
            children: [
              _ThemePreview(palette: palette),
              const SizedBox(width: 13),
              Expanded(
                child: Text(
                  ThemeController.labelFor(skin),
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              if (selected)
                Icon(Icons.check_circle, color: palette.primary, size: 20),
            ],
          ),
        ),
      ),
    );
  }
}

class _ThemePreview extends StatelessWidget {
  const _ThemePreview({required this.palette});

  final ThemePalette palette;

  @override
  Widget build(BuildContext context) {
    final swatches = [
      palette.primary,
      palette.accent,
      palette.background,
    ];
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (final color in swatches)
          Container(
            width: 19,
            height: 19,
            margin: const EdgeInsets.only(right: 5),
            decoration: BoxDecoration(
              color: color,
              shape: BoxShape.circle,
              border: Border.all(color: Colors.white24),
            ),
          ),
      ],
    );
  }
}
