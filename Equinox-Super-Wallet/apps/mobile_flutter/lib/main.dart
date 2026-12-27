import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:forui/forui.dart';
import 'eqx_auth_screen.dart';
import 'eqx_clean_merchant_tab.dart';
import 'eqx_clean_wallet_tab.dart';
import 'eqx_easy_pay_sheet.dart';
import 'eqx_i18n.dart';
import 'eqx_launchpad_tab.dart';
import 'eqx_live_market.dart';
import 'eqx_swap_screen.dart';
import 'eqx_pos_pay_any_coin.dart';
import 'eqx_multichain_vault.dart';
import 'eqx_v2_rpc_sheet.dart';
import 'screens/portfolio_analytics_screen.dart';
import 'services/dapp_request_service.dart';
import 'services/biometric_service.dart';
import 'services/equinox_intent_service.dart';
import 'services/eqx_web_helper.dart';
import 'services/network_controller.dart';
import 'services/social_auth_service.dart';
import 'services/theme_controller.dart';
import 'theme/equinox_design_tokens.dart';
import 'widgets/network_switcher_pill.dart';

const _dappChainNames = <String, String>{
  '0x2475': 'Equinox Network (L1)',
  '0x4b85': 'Equinox Testnet (Legacy)',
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
    backgroundColor: WidgetStateProperty.resolveWith((states) {
      if (states.contains(WidgetState.disabled)) {
        return ThemePalette.disabledSurface;
      }
      if (states.contains(WidgetState.hovered)) {
        return Color.lerp(palette.primary, Colors.white, 0.08)!;
      }
      return palette.primary;
    }),
    foregroundColor: WidgetStateProperty.resolveWith((states) {
      if (states.contains(WidgetState.disabled)) {
        return ThemePalette.disabledText;
      }
      return palette.onPrimary;
    }),
    side: WidgetStateProperty.resolveWith((states) {
      if (states.contains(WidgetState.disabled)) {
        return const BorderSide(color: ThemePalette.disabledBorder);
      }
      return BorderSide.none;
    }),
    overlayColor: WidgetStatePropertyAll(Colors.white.withValues(alpha: 0.08)),
    elevation: const WidgetStatePropertyAll(0),
    padding: const WidgetStatePropertyAll(
      EdgeInsets.symmetric(horizontal: 20, vertical: 14),
    ),
    shape: const WidgetStatePropertyAll(
      RoundedRectangleBorder(
        borderRadius: BorderRadius.all(Radius.circular(12)),
      ),
    ),
  );
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await ThemeController.initialize();
  await NetworkController.instance.initialize();
  await EquinoxDeepLinkController.instance.initialize();
  runApp(const EquinoxSuperWalletApp());
}

class EquinoxSuperWalletApp extends StatelessWidget {
  const EquinoxSuperWalletApp({
    super.key,
    this.socialAuthService = const SocialAuthService(),
  });

  final SocialAuthService socialAuthService;

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        final eqxTokens = ThemeController.designTokensFor(skin);
        final theme = ThemeData.dark().copyWith(
          primaryColor: eqxTokens.accentPrimary,
          scaffoldBackgroundColor: eqxTokens.bgCanvas,
          canvasColor: eqxTokens.bgCanvas,
          cardColor: eqxTokens.bgSurfaceElevated,
          dividerColor: eqxTokens.borderHairline,
          appBarTheme: AppBarTheme(
            backgroundColor: eqxTokens.bgCanvas,
            foregroundColor: eqxTokens.textPrimary,
            surfaceTintColor: Colors.transparent,
            elevation: 0,
          ),
          cardTheme: CardThemeData(
            color: eqxTokens.bgSurfaceElevated,
            surfaceTintColor: Colors.transparent,
            margin: EdgeInsets.zero,
            shape: RoundedRectangleBorder(
              borderRadius: const BorderRadius.all(
                Radius.circular(EquinoxRadii.bentoSm),
              ),
              side: BorderSide(
                color: eqxTokens.borderHairline,
                width: eqxTokens.borderWidthHairline,
              ),
            ),
          ),
          filledButtonTheme: FilledButtonThemeData(
            style: _primaryGradientButtonStyle(palette),
          ),
          elevatedButtonTheme: ElevatedButtonThemeData(
            style: _primaryGradientButtonStyle(palette),
          ),
          outlinedButtonTheme: OutlinedButtonThemeData(
            style: OutlinedButton.styleFrom(
              foregroundColor: eqxTokens.textPrimary,
              backgroundColor: eqxTokens.bgSurfaceElevated,
              side: BorderSide(color: eqxTokens.borderInteractive),
              padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 14),
              shape: const RoundedRectangleBorder(
                borderRadius: BorderRadius.all(Radius.circular(10)),
              ),
            ),
          ),
          inputDecorationTheme: InputDecorationTheme(
            filled: true,
            fillColor: eqxTokens.bgInputWell,
            hintStyle: TextStyle(color: eqxTokens.textMuted, fontSize: 13),
            contentPadding:
                const EdgeInsets.symmetric(horizontal: 14, vertical: 14),
            border: OutlineInputBorder(
              borderRadius: const BorderRadius.all(
                Radius.circular(EquinoxRadii.sm),
              ),
              borderSide: BorderSide(color: eqxTokens.borderInteractive),
            ),
            enabledBorder: OutlineInputBorder(
              borderRadius: const BorderRadius.all(
                Radius.circular(EquinoxRadii.sm),
              ),
              borderSide: BorderSide(color: eqxTokens.borderInteractive),
            ),
            focusedBorder: OutlineInputBorder(
              borderRadius: const BorderRadius.all(
                Radius.circular(EquinoxRadii.sm),
              ),
              borderSide: BorderSide(color: eqxTokens.borderFocus, width: 1.5),
            ),
          ),
          colorScheme: ColorScheme.dark(
            surface: eqxTokens.bgSurfaceElevated,
            primary: eqxTokens.accentPrimary,
            secondary: eqxTokens.accentSecondary,
            tertiary: eqxTokens.accentSecondary,
            onPrimary: eqxTokens.onAccentPrimary,
            onSecondary: eqxTokens.onAccentSecondary,
            error: eqxTokens.statusDangerText,
            outline: eqxTokens.borderInteractive,
            outlineVariant: eqxTokens.borderHairline,
          ),
          progressIndicatorTheme: ProgressIndicatorThemeData(
            color: eqxTokens.accentPrimary,
          ),
          switchTheme: SwitchThemeData(
            thumbColor: WidgetStatePropertyAll(eqxTokens.accentPrimary),
            trackColor: WidgetStatePropertyAll(
              eqxTokens.accentPrimary.withValues(alpha: 0.35),
            ),
          ),
          splashFactory: InkSparkle.splashFactory,
          extensions: <ThemeExtension<dynamic>>[eqxTokens],
        );
        return MaterialApp(
          title: 'Equinox Wallet',
          debugShowCheckedModeBanner: false,
          localizationsDelegates: FLocalizations.localizationsDelegates,
          supportedLocales: FLocalizations.supportedLocales,
          theme: theme,
          builder: (context, child) {
            final isTouch = MediaQuery.sizeOf(context).width < 900;
            return FTheme(
              data: buildEqxForuiTheme(palette, touch: isTouch),
              child: child ?? const SizedBox.shrink(),
            );
          },
          onGenerateRoute: (settings) {
            final name = settings.name;
            if (name != null && EquinoxDeepLinkParser.isEquinoxDeepLink(name)) {
              unawaited(
                EquinoxDeepLinkController.instance
                    .handleUriString(name)
                    .catchError((_) => throw StateError('Ignored invalid link')),
              );
            }
            return MaterialPageRoute<void>(
              builder: (_) =>
                  _EqxRootGate(socialAuthService: socialAuthService),
            );
          },
          home: _EqxRootGate(socialAuthService: socialAuthService),
        );
      },
    );
  }
}

class _EqxRootGate extends StatefulWidget {
  const _EqxRootGate({this.socialAuthService = const SocialAuthService()});

  final SocialAuthService socialAuthService;

  @override
  State<_EqxRootGate> createState() => _EqxRootGateState();
}

class _EqxRootGateState extends State<_EqxRootGate>
    with WidgetsBindingObserver {
  bool _unlocked = false;
  bool _showWelcome = false;
  int _initialShellTab = 0;
  bool _dappPromptHandled = false;
  String _vaultName = 'Main Vault';
  String _vaultAddress = '';

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  Future<bool> didPushRouteInformation(RouteInformation routeInformation) async {
    final raw = routeInformation.uri.toString();
    if (EquinoxDeepLinkParser.isEquinoxDeepLink(raw)) {
      try {
        await EquinoxDeepLinkController.instance.handleUriString(raw);
      } catch (_) {}
      return true;
    }
    return false;
  }

  void _onAuthenticated(String name, String address) {
    if (!EqxMultiChainVault.isUnlocked) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(
          content: Text(
            'Vault is locked. Unlock with your password or create/import a seed vault.',
          ),
          backgroundColor: Color(0xFFF43F5E),
        ),
      );
      return;
    }
    final isDappRequest = Uri.base.queryParameters['dappRequest'] == 'true';
    final hasDeepLink =
        EquinoxDeepLinkController.instance.pendingIntent != null;
    setState(() {
      _vaultName = name;
      _vaultAddress = address;
      _unlocked = true;
      _showWelcome = !isDappRequest && !hasDeepLink;
      _initialShellTab = 0;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      unawaited(_handleDappRequest());
    });
  }

  void _signOut() {
    EqxMultiChainVault.lockVault();
    setState(() {
      _unlocked = false;
      _showWelcome = false;
    });
  }

  void _switchVault() {
    EqxMultiChainVault.lockVault();
    setState(() {
      _unlocked = false;
      _showWelcome = false;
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
        socialAuthService: widget.socialAuthService,
      );
    }
    if (_showWelcome) {
      return _EqxPostAuthWelcomeScreen(
        vaultName: _vaultName,
        vaultAddress: _vaultAddress,
        onContinue: (tabIndex) {
          setState(() {
            _initialShellTab = tabIndex;
            _showWelcome = false;
          });
        },
      );
    }
    return EquinoxCleanShell(
      vaultName: _vaultName,
      vaultAddress: _vaultAddress,
      initialIndex: _initialShellTab,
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
    return FDialog(
      constraints: const BoxConstraints(minWidth: 300, maxWidth: 460),
      builder: (context, style) => Padding(
        padding: const EdgeInsets.all(22),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                FBadge(
                  variant: FBadgeVariant.outline,
                  child: Text(
                    isConnection
                        ? 'DAPP CONNECT'
                        : isSigning
                            ? 'SIGNATURE'
                            : 'NETWORK',
                    style: TextStyle(
                      color: palette.primary,
                      fontSize: 10,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 0.7,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Text(
              isConnection
                  ? 'Connect to Equinox?'
                  : isSigning
                      ? 'Sign message?'
                      : 'Switch network?',
              style: style.titleTextStyle.copyWith(fontSize: 18),
            ),
            const SizedBox(height: 12),
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 340),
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
                        style:
                            const TextStyle(color: Colors.white, fontSize: 12),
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
                          style: const TextStyle(
                              color: Colors.white60, fontSize: 10),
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
            const SizedBox(height: 18),
            Wrap(
              alignment: WrapAlignment.end,
              spacing: 10,
              runSpacing: 8,
              children: [
                FButton(
                  variant: FButtonVariant.outline,
                  size: FButtonSizeVariant.sm,
                  mainAxisSize: MainAxisSize.min,
                  onPress: () => Navigator.of(context).pop(false),
                  child: const Text('Reject'),
                ),
                FButton(
                  variant: FButtonVariant.primary,
                  size: FButtonSizeVariant.sm,
                  mainAxisSize: MainAxisSize.min,
                  onPress: () => Navigator.of(context).pop(true),
                  child: const Text('Approve'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class EquinoxCleanShell extends StatefulWidget {
  final String vaultName;
  final String vaultAddress;
  final int initialIndex;
  final VoidCallback onSignOut;
  final VoidCallback? onSwitchVault;
  final ValueChanged<bool>? onBiometricLockChanged;

  const EquinoxCleanShell({
    super.key,
    required this.vaultName,
    required this.vaultAddress,
    this.initialIndex = 0,
    required this.onSignOut,
    this.onSwitchVault,
    this.onBiometricLockChanged,
  });

  @override
  State<EquinoxCleanShell> createState() => _EquinoxCleanShellState();
}

class _EquinoxCleanShellState extends State<EquinoxCleanShell> {
  static const double _sidebarWidth = 236;
  static const double _desktopPinnedBreakpoint = 1024;

  late int _index;
  late final List<Widget> _pages;
  bool _hasInitializedSidebar = false;
  bool _userUnpinnedDesktop = false;
  bool _sidebarOpen = false;
  bool _sidebarPinned = false;
  Timer? _hoverCloseTimer;

  @override
  void initState() {
    super.initState();
    _pages = [
      EqxCleanWalletTab(
        onOpenSwapIntent: _handleParsedIntent,
        onOpenPortfolio: () => _selectPage(4),
      ),
      const EqxSwapScreen(),
      const EqxLiveMarketTab(),
      const EqxLaunchpadTab(),
      const PortfolioAnalyticsScreen(),
    ];
    _index = widget.initialIndex.clamp(0, _pages.length - 1);
    EquinoxDeepLinkController.instance.addListener(_onDeepLinkQueued);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _consumePendingDeepLink();
    });
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final width = MediaQuery.sizeOf(context).width;
    if (!_hasInitializedSidebar) {
      _hasInitializedSidebar = true;
      if (width >= _desktopPinnedBreakpoint) {
        _sidebarPinned = true;
        _sidebarOpen = true;
      }
      return;
    }
    if (width < _desktopPinnedBreakpoint && _sidebarPinned) {
      _sidebarPinned = false;
      _sidebarOpen = false;
    } else if (width >= _desktopPinnedBreakpoint &&
        !_sidebarPinned &&
        !_userUnpinnedDesktop) {
      _sidebarPinned = true;
      _sidebarOpen = true;
    }
  }

  static const List<String> _pageTitles = [
    'Dashboard',
    'Swap',
    'Markets Terminal',
    'Launchpad',
    'Portfolio & PnL',
  ];

  void _onDeepLinkQueued() {
    if (!mounted) return;
    _consumePendingDeepLink();
  }

  void _consumePendingDeepLink() {
    final pending = EquinoxDeepLinkController.instance.consumePendingIntent();
    if (pending != null) {
      _handleParsedIntent(pending);
    }
  }

  void _handleParsedIntent(EquinoxParsedIntent intent) {
    if (!mounted) return;
    if (intent.kind == EquinoxIntentKind.swap) {
      EquinoxIntentController.instance.queueSwapPrefill(intent);
      _selectPage(1);
      return;
    }

    _selectPage(0);
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => EqxEasyPaySheet(
        initialAsset: intent.asset,
        initialAmount: intent.amountText,
        initialRecipient: intent.recipient,
        initialNote: intent.memo,
        intentSourceLabel: intent.source == EquinoxIntentSource.deepLink
            ? 'equinox://pay Deep Link'
            : 'AI Intent Command',
      ),
    );
  }

  @override
  void dispose() {
    EquinoxDeepLinkController.instance.removeListener(_onDeepLinkQueued);
    _hoverCloseTimer?.cancel();
    super.dispose();
  }

  void _openSidebar() {
    _hoverCloseTimer?.cancel();
    if (!_sidebarOpen) {
      setState(() => _sidebarOpen = true);
    }
  }

  void _scheduleCloseSidebar() {
    if (_sidebarPinned) return;
    _hoverCloseTimer?.cancel();
    _hoverCloseTimer = Timer(const Duration(milliseconds: 180), () {
      if (mounted && !_sidebarPinned && _sidebarOpen) {
        setState(() => _sidebarOpen = false);
      }
    });
  }

  void _closeSidebarNow() {
    _hoverCloseTimer?.cancel();
    if (!_sidebarPinned && _sidebarOpen) {
      setState(() => _sidebarOpen = false);
    }
  }

  void _selectPage(int index) {
    setState(() {
      _index = index;
      if (!_sidebarPinned) _sidebarOpen = false;
    });
  }

  void _openMerchantPos() {
    _closeSidebarNow();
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
                    color: palette.primary,
                    borderRadius: const BorderRadius.all(Radius.circular(10)),
                  ),
                  indicatorSize: TabBarIndicatorSize.tab,
                  labelColor: palette.onPrimary,
                  unselectedLabelColor: const Color(0xFF9CA3AF),
                  labelStyle: const TextStyle(
                      fontWeight: FontWeight.w700, fontSize: 12),
                  dividerColor: Colors.transparent,
                  tabs: const [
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
    _closeSidebarNow();
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => const _AppearanceSheet(),
    );
  }

  void _openSettings() {
    _closeSidebarNow();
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
    _closeSidebarNow();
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
        return ValueListenableBuilder<PremiumSkin>(
          valueListenable: ThemeController.skin,
          builder: (context, skin, _) {
            final theme = Theme.of(context);
            final palette = ThemeController.paletteFor(skin);
            final eqxTokens = ThemeController.designTokensFor(skin);
            final isDesktop = MediaQuery.of(context).size.width >= 900;

            return Theme(
              data: theme.copyWith(
                extensions: <ThemeExtension<dynamic>>[eqxTokens],
              ),
              child: FTheme(
                data: buildEqxForuiTheme(palette, touch: !isDesktop),
                child: isDesktop
                    ? _buildDesktopSlideShell(palette)
                    : _buildMobileShell(theme, palette),
              ),
            );
          },
        );
      },
    );
  }

  // Full-Width Desktop Shell with Auto-Slide Navigation Sidebar
  Widget _buildDesktopSlideShell(ThemePalette palette) {
    final mainContent = Column(
      children: [
        // Slim Pro Exchange Top Header Bar
        Container(
          height: 56,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: palette.background,
            border: Border(
              bottom: BorderSide(
                color: Colors.white.withValues(alpha: 0.08),
              ),
            ),
          ),
          child: Row(
            children: [
              // Slide Sidebar Toggle Button
              FButton.icon(
                variant: _sidebarOpen
                    ? FButtonVariant.secondary
                    : FButtonVariant.outline,
                size: FButtonSizeVariant.sm,
                semanticsTooltip: _sidebarOpen ? 'Close Menu' : 'Slide Menu',
                semanticsLabel: _sidebarOpen ? 'Close Menu' : 'Slide Menu',
                onPress: () {
                  setState(() {
                    if (_sidebarPinned) {
                      _sidebarPinned = false;
                      _sidebarOpen = false;
                      _userUnpinnedDesktop = true;
                    } else {
                      _sidebarOpen = !_sidebarOpen;
                    }
                  });
                },
                child: Icon(
                  _sidebarOpen ? Icons.menu_open_rounded : Icons.menu_rounded,
                  color: _sidebarOpen ? palette.primary : Colors.white70,
                  size: 17,
                ),
              ),
              const SizedBox(width: 10),
              // Quick Brand Badge
              FBadge(
                variant: FBadgeVariant.secondary,
                style: FBadgeStyleDelta.delta(
                  decoration: DecorationDelta.value(
                    BoxDecoration(
                      color: palette.primary.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(7),
                      border: Border.all(
                        color: palette.primary.withValues(alpha: 0.45),
                      ),
                    ),
                  ),
                  labelTextStyle: TextStyleDelta.delta(
                    color: palette.primary,
                    fontSize: 10.5,
                    fontWeight: FontWeight.w900,
                    letterSpacing: 0.6,
                  ),
                ),
                child: const Text('EQX'),
              ),
              const SizedBox(width: 10),
              Text(
                _pageTitles[_index],
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 15.5,
                  fontWeight: FontWeight.w700,
                  letterSpacing: -0.2,
                ),
              ),
              const SizedBox(width: 8),
              FBadge(
                variant: FBadgeVariant.outline,
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 6,
                      height: 6,
                      decoration: BoxDecoration(
                        color: palette.primary,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 5),
                    const Text(
                      'PRO',
                      style: TextStyle(
                        fontSize: 9.5,
                        fontWeight: FontWeight.w800,
                        letterSpacing: 0.6,
                      ),
                    ),
                  ],
                ),
              ),
              const Spacer(),
              const NetworkSwitcherPill(compact: true),
              const SizedBox(width: 8),
              FButton(
                variant: FButtonVariant.outline,
                size: FButtonSizeVariant.sm,
                mainAxisSize: MainAxisSize.min,
                onPress: _openMerchantPos,
                prefix: Icon(
                  Icons.storefront_rounded,
                  color: palette.primary,
                  size: 14,
                ),
                child: const Text(
                  'POS',
                  style: TextStyle(fontSize: 11.5, fontWeight: FontWeight.w700),
                ),
              ),
              const SizedBox(width: 8),
              _buildAccountMenuButton(palette, showName: true),
            ],
          ),
        ),
        Expanded(
          child: IndexedStack(index: _index, children: _pages),
        ),
      ],
    );

    // If pinned, render inline; by default (unpinned) it's a 0px-footprint slide-over drawer!
    if (_sidebarPinned) {
      return Scaffold(
        backgroundColor: palette.background,
        body: Row(
          children: [
            SizedBox(
              width: _sidebarWidth,
              child: _buildSidebarPanel(palette),
            ),
            Expanded(child: mainContent),
          ],
        ),
      );
    }

    return Scaffold(
      backgroundColor: palette.background,
      body: Stack(
        children: [
          Positioned.fill(child: mainContent),

          // Left-Edge Invisible Hover + Swipe-Right Trigger Strip
          Positioned(
            left: 0,
            top: 56,
            bottom: 0,
            width: 16,
            child: MouseRegion(
              onEnter: (_) => _openSidebar(),
              child: GestureDetector(
                behavior: HitTestBehavior.translucent,
                onHorizontalDragUpdate: (details) {
                  if (details.delta.dx > 4) _openSidebar();
                },
                onTap: _openSidebar,
              ),
            ),
          ),

          // Subtle Left-Edge Slide Indicator Handle (Visible when closed)
          if (!_sidebarOpen)
            Positioned(
              left: 0,
              top: 0,
              bottom: 0,
              child: Center(
                child: MouseRegion(
                  onEnter: (_) => _openSidebar(),
                  child: GestureDetector(
                    onTap: _openSidebar,
                    onHorizontalDragUpdate: (details) {
                      if (details.delta.dx > 3) _openSidebar();
                    },
                    child: Container(
                      width: 14,
                      height: 54,
                      decoration: BoxDecoration(
                        color: palette.surface.withValues(alpha: 0.88),
                        borderRadius: const BorderRadius.horizontal(
                          right: Radius.circular(8),
                        ),
                        border: Border(
                          top: BorderSide(color: palette.border),
                          right: BorderSide(color: palette.border),
                          bottom: BorderSide(color: palette.border),
                        ),
                      ),
                      child: Icon(
                        Icons.chevron_right_rounded,
                        color: palette.primary.withValues(alpha: 0.8),
                        size: 13,
                      ),
                    ),
                  ),
                ),
              ),
            ),

          // Soft Dimmed Scrim when Slide Sidebar is open
          if (_sidebarOpen)
            Positioned.fill(
              child: GestureDetector(
                onTap: _closeSidebarNow,
                onHorizontalDragUpdate: (details) {
                  if (details.delta.dx < -4) _closeSidebarNow();
                },
                child: Container(
                  color: Colors.black.withValues(alpha: 0.45),
                ),
              ),
            ),

          // Animated Slide-Over Navigation Drawer
          AnimatedPositioned(
            duration: const Duration(milliseconds: 220),
            curve: Curves.easeOutCubic,
            left: _sidebarOpen ? 0 : -(_sidebarWidth + 12),
            top: 0,
            bottom: 0,
            width: _sidebarWidth,
            child: IgnorePointer(
              ignoring: !_sidebarOpen,
              child: MouseRegion(
                onEnter: (_) => _hoverCloseTimer?.cancel(),
                onExit: (_) => _scheduleCloseSidebar(),
                child: GestureDetector(
                  onHorizontalDragUpdate: (details) {
                    if (details.delta.dx < -5) _closeSidebarNow();
                  },
                  child: Material(
                    color: Colors.transparent,
                    elevation: _sidebarOpen ? 18 : 0,
                    child: _buildSidebarPanel(palette),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildExchangeSidebarItem({
    required ThemePalette palette,
    required IconData icon,
    required String label,
    required VoidCallback onPress,
    bool selected = false,
  }) {
    final item = FSidebarItem(
      icon: Icon(icon),
      label: Text(label),
      selected: selected,
      onPress: onPress,
    );
    if (!selected) return item;
    return DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.centerLeft,
          end: Alignment.centerRight,
          colors: [
            palette.primary.withValues(alpha: 0.18),
            palette.primary.withValues(alpha: 0.04),
          ],
        ),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: palette.primary.withValues(alpha: 0.34)),
      ),
      child: Stack(
        alignment: Alignment.centerLeft,
        children: [
          Positioned(
            left: 3,
            top: 9,
            bottom: 9,
            child: Container(
              width: 3,
              decoration: BoxDecoration(
                color: palette.primary,
                borderRadius: BorderRadius.circular(4),
                boxShadow: [
                  BoxShadow(
                    color: palette.primary.withValues(alpha: 0.75),
                    blurRadius: 8,
                  ),
                ],
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.only(left: 4),
            child: item,
          ),
        ],
      ),
    );
  }

  Widget _buildSidebarPanel(ThemePalette palette) {
    final itemStyle = FSidebarItemStyleDelta.delta(
      padding: const EdgeInsetsGeometryDelta.value(
        EdgeInsets.symmetric(horizontal: 11, vertical: 10),
      ),
      borderRadius: BorderRadius.circular(10),
      backgroundColor: FVariants<FTappableVariantConstraint, FTappableVariant, Color, Delta>(
        Colors.transparent,
        variants: {
          [FTappableVariant.selected]: Colors.transparent,
          [FTappableVariant.hovered, FTappableVariant.pressed]:
              palette.raisedSurface.withValues(alpha: 0.85),
        },
      ),
      textStyle: FVariants<FTappableVariantConstraint, FTappableVariant, TextStyle, TextStyleDelta>.from(
        const TextStyle(
          color: Color(0xFFA1A1AA),
          fontSize: 13,
          fontWeight: FontWeight.w500,
          overflow: TextOverflow.ellipsis,
          height: 1.1,
        ),
        variants: {
          [FTappableVariant.selected]: const TextStyleDelta.delta(
            color: Colors.white,
            fontWeight: FontWeight.w700,
          ),
          [FTappableVariant.hovered]: const TextStyleDelta.delta(
            color: Colors.white,
          ),
        },
      ),
      iconStyle: FVariants<FTappableVariantConstraint, FTappableVariant, IconThemeData, IconThemeDataDelta>.from(
        const IconThemeData(color: Color(0xFFA1A1AA), size: 17),
        variants: {
          [FTappableVariant.selected]: IconThemeDataDelta.delta(
            color: palette.primary,
          ),
          [FTappableVariant.hovered]: const IconThemeDataDelta.delta(
            color: Colors.white,
          ),
        },
      ),
    );

    return FSidebar(
      style: FSidebarStyleDelta.delta(
        constraints: const BoxConstraints.tightFor(width: _sidebarWidth),
        decoration: DecorationDelta.value(
          BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topCenter,
              end: Alignment.bottomCenter,
              colors: [
                palette.cardGradientTop,
                palette.background,
              ],
            ),
            border: Border(
              right: BorderSide(color: Colors.white.withValues(alpha: 0.08)),
            ),
          ),
        ),
        headerPadding: const EdgeInsetsGeometryDelta.value(EdgeInsets.zero),
        contentPadding: const EdgeInsetsGeometryDelta.value(
          EdgeInsets.symmetric(vertical: 10),
        ),
        footerPadding: const EdgeInsetsGeometryDelta.value(
          EdgeInsets.fromLTRB(12, 8, 12, 14),
        ),
        groupStyle: FSidebarGroupStyleDelta.delta(
          padding: const EdgeInsetsDelta.value(
            EdgeInsets.symmetric(horizontal: 10),
          ),
          labelStyle: const TextStyleDelta.delta(
            color: Color(0xFF71717A),
            fontSize: 10,
            fontWeight: FontWeight.w700,
            letterSpacing: 1.0,
          ),
          childrenSpacing: 4,
          childrenPadding: const EdgeInsetsGeometryDelta.value(
            EdgeInsets.only(bottom: 14),
          ),
          itemStyle: itemStyle,
        ),
      ),
      header: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 14, 10, 14),
            child: Row(
              children: [
                Container(
                  width: 34,
                  height: 34,
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.topLeft,
                      end: Alignment.bottomRight,
                      colors: [
                        palette.primary.withValues(alpha: 0.24),
                        palette.raisedSurface,
                      ],
                    ),
                    borderRadius: BorderRadius.circular(9),
                    border: Border.all(
                      color: palette.primary.withValues(alpha: 0.5),
                    ),
                  ),
                  alignment: Alignment.center,
                  child: Text(
                    'EQX',
                    style: TextStyle(
                      color: palette.primary,
                      fontWeight: FontWeight.w900,
                      fontSize: 10.5,
                      letterSpacing: 0.5,
                    ),
                  ),
                ),
                const SizedBox(width: 9),
                const Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Equinox',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: Colors.white,
                          fontSize: 15,
                          fontWeight: FontWeight.w800,
                        ),
                      ),
                      Text(
                        'PRO TERMINAL',
                        style: TextStyle(
                          color: Color(0xFF71717A),
                          fontSize: 8.5,
                          fontWeight: FontWeight.w700,
                          letterSpacing: 1.0,
                        ),
                      ),
                    ],
                  ),
                ),
                FButton.icon(
                  variant: _sidebarPinned
                      ? FButtonVariant.secondary
                      : FButtonVariant.ghost,
                  size: FButtonSizeVariant.xs,
                  semanticsTooltip:
                      _sidebarPinned ? 'Switch to Auto-Slide' : 'Pin Sidebar',
                  semanticsLabel:
                      _sidebarPinned ? 'Switch to Auto-Slide' : 'Pin Sidebar',
                  onPress: () {
                    setState(() {
                      _sidebarPinned = !_sidebarPinned;
                      _userUnpinnedDesktop = !_sidebarPinned;
                      if (_sidebarPinned) _sidebarOpen = true;
                    });
                  },
                  child: Icon(
                    _sidebarPinned
                        ? Icons.push_pin_rounded
                        : Icons.push_pin_outlined,
                    color: _sidebarPinned
                        ? palette.primary
                        : const Color(0xFF71717A),
                    size: 15,
                  ),
                ),
              ],
            ),
          ),
          const FDivider(
            style: FDividerStyleDelta.delta(
              padding: EdgeInsetsGeometryDelta.value(EdgeInsets.zero),
            ),
          ),
        ],
      ),
      footer: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          _buildSidebarSkinToggle(palette),
          const SizedBox(height: 10),
          FButton(
            variant: FButtonVariant.destructive,
            size: FButtonSizeVariant.sm,
            onPress: widget.onSignOut,
            prefix: const Icon(Icons.logout_rounded, size: 16),
            child: const Text(
              'Lock Vault',
              style: TextStyle(fontSize: 12.5, fontWeight: FontWeight.w700),
            ),
          ),
        ],
      ),
      children: [
        FSidebarGroup(
          label: const Text('OVERVIEW'),
          children: [
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.grid_view_rounded,
              label: 'Dashboard',
              selected: _index == 0,
              onPress: () => _selectPage(0),
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.candlestick_chart_rounded,
              label: 'Markets',
              selected: _index == 2,
              onPress: () => _selectPage(2),
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.swap_horiz_rounded,
              label: 'Swap',
              selected: _index == 1,
              onPress: () => _selectPage(1),
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.rocket_launch_rounded,
              label: 'Launchpad',
              selected: _index == 3,
              onPress: () => _selectPage(3),
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.pie_chart_outline_rounded,
              label: 'Portfolio',
              selected: _index == 4,
              onPress: () => _selectPage(4),
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.storefront_rounded,
              label: 'Merchant POS',
              onPress: _openMerchantPos,
            ),
          ],
        ),
        FSidebarGroup(
          label: const Text('ACCOUNT'),
          children: [
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.hub_outlined,
              label: 'Network & RPC',
              onPress: _openNetworkRpcConsole,
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.palette_outlined,
              label: 'Appearance',
              onPress: _openAppearance,
            ),
            _buildExchangeSidebarItem(
              palette: palette,
              icon: Icons.security_rounded,
              label: 'Security & Seed',
              onPress: _openSettings,
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildSidebarSkinToggle(ThemePalette palette) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: palette.background,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: palette.border),
      ),
      child: Row(
        children: [
          _skinChip(palette, PremiumSkin.obsidianEmerald, 'Obsidian'),
          const SizedBox(width: 2),
          _skinChip(palette, PremiumSkin.royalGoldVip, 'Gold'),
          const SizedBox(width: 2),
          _skinChip(palette, PremiumSkin.pureOledStealth, 'OLED'),
        ],
      ),
    );
  }

  Widget _skinChip(ThemePalette palette, PremiumSkin skin, String label) {
    final active = ThemeController.currentSkin == skin;
    return Expanded(
      child: FButton(
        variant: active ? FButtonVariant.secondary : FButtonVariant.ghost,
        size: FButtonSizeVariant.xs,
        selected: active,
        style: FButtonStyleDelta.delta(
          contentStyle: FButtonContentStyleDelta.delta(
            padding: const EdgeInsetsGeometryDelta.value(
              EdgeInsets.symmetric(horizontal: 4, vertical: 6),
            ),
          ),
        ),
        onPress: () => ThemeController.setSkin(skin),
        child: Text(
          label,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: TextStyle(
            color: active ? Colors.white : const Color(0xFF71717A),
            fontSize: 10,
            fontWeight: active ? FontWeight.w700 : FontWeight.w500,
          ),
        ),
      ),
    );
  }

  // Mobile & Extension Popup Shell (< 900px)
  Widget _buildMobileShell(ThemeData theme, ThemePalette palette) {
    return Scaffold(
      backgroundColor: theme.scaffoldBackgroundColor,
      appBar: AppBar(
        backgroundColor: theme.scaffoldBackgroundColor,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        toolbarHeight: 60,
        titleSpacing: 12,
        title: FBadge(
          variant: FBadgeVariant.outline,
          style: FBadgeStyleDelta.delta(
            decoration: DecorationDelta.value(
              BoxDecoration(
                color: palette.surface,
                borderRadius: BorderRadius.circular(24),
                border: Border.all(color: palette.border),
              ),
            ),
            padding: const EdgeInsetsGeometryDelta.value(
              EdgeInsets.symmetric(horizontal: 8, vertical: 5),
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 22,
                height: 22,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: palette.primary.withValues(alpha: 0.16),
                  border:
                      Border.all(color: palette.primary.withValues(alpha: 0.5)),
                ),
                alignment: Alignment.center,
                child: Text(
                  'E',
                  style: TextStyle(
                    color: palette.primary,
                    fontWeight: FontWeight.w900,
                    fontSize: 11,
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
          Padding(
            padding: const EdgeInsets.only(right: 6),
            child: Center(
              child: FButton(
                variant: FButtonVariant.outline,
                size: FButtonSizeVariant.xs,
                mainAxisSize: MainAxisSize.min,
                onPress: _openMerchantPos,
                prefix: Icon(
                  Icons.storefront_rounded,
                  color: palette.primary,
                  size: 13,
                ),
                child: const Text(
                  'POS',
                  style: TextStyle(fontSize: 11, fontWeight: FontWeight.w700),
                ),
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.only(right: 6),
            child: Center(
              child: FButton.icon(
                variant: FButtonVariant.outline,
                size: FButtonSizeVariant.xs,
                semanticsTooltip: 'Expand View',
                semanticsLabel: 'Expand View',
                onPress: openFullTab,
                child: const Icon(
                  Icons.open_in_full_rounded,
                  color: Colors.white70,
                  size: 14,
                ),
              ),
            ),
          ),
          Center(child: _buildAccountMenuButton(palette, showName: false)),
          const SizedBox(width: 8),
        ],
      ),
      body: IndexedStack(index: _index, children: _pages),
      bottomNavigationBar: FBottomNavigationBar(
        index: _index,
        onChange: (i) => setState(() => _index = i),
        children: const [
          FBottomNavigationBarItem(
            icon: Icon(Icons.account_balance_wallet_rounded, size: 20),
            label: Text('Wallet', maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          FBottomNavigationBarItem(
            icon: Icon(Icons.swap_horiz_rounded, size: 20),
            label: Text('Swap', maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          FBottomNavigationBarItem(
            icon: Icon(Icons.candlestick_chart_rounded, size: 20),
            label: Text('Markets', maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          FBottomNavigationBarItem(
            icon: Icon(Icons.rocket_launch_rounded, size: 20),
            label: Text('Launch', maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          FBottomNavigationBarItem(
            icon: Icon(Icons.pie_chart_outline_rounded, size: 20),
            label: Text('Portfolio', maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
        ],
      ),
    );
  }

  Widget _buildAccountMenuButton(ThemePalette palette,
      {required bool showName}) {
    return FPopoverMenu(
      menuAnchor: Alignment.topRight,
      childAnchor: Alignment.bottomRight,
      spacing: const FPortalSpacing(6),
      menuBuilder: (context, controller, _) => [
        FItemGroup(
          children: [
            FItem(
              enabled: false,
              title: Text(
                widget.vaultName,
                style: const TextStyle(
                  color: Colors.white,
                  fontWeight: FontWeight.w600,
                  fontSize: 13,
                ),
              ),
              subtitle: Text(
                'Self-Custody Vault',
                style: TextStyle(color: palette.primary, fontSize: 11),
              ),
            ),
          ],
        ),
        FItemGroup(
          children: [
            FItem(
              prefix: Icon(
                Icons.hub_outlined,
                color: NetworkColors.forNetwork(
                  NetworkController.instance.activeNetwork,
                ),
                size: 17,
              ),
              title: const Text('Network & RPC Settings'),
              onPress: () {
                controller.hide();
                _openNetworkRpcConsole();
              },
            ),
            FItem(
              prefix:
                  Icon(Icons.palette_outlined, color: palette.primary, size: 17),
              title: const Text('Appearance / Theme'),
              onPress: () {
                controller.hide();
                _openAppearance();
              },
            ),
            FItem(
              prefix:
                  Icon(Icons.security_rounded, color: palette.primary, size: 17),
              title: const Text('Settings & Recovery Phrase'),
              onPress: () {
                controller.hide();
                _openSettings();
              },
            ),
          ],
        ),
        FItemGroup(
          children: [
            FItem(
              prefix: const Icon(
                Icons.switch_account_rounded,
                color: Colors.white70,
                size: 17,
              ),
              title: const Text('Switch / Create Vault'),
              onPress: () {
                controller.hide();
                if (widget.onSwitchVault != null) {
                  widget.onSwitchVault!();
                } else {
                  widget.onSignOut();
                }
              },
            ),
            FItem(
              variant: FItemVariant.destructive,
              prefix: const Icon(Icons.logout_rounded, size: 17),
              title: const Text('Lock & Sign Out'),
              onPress: () {
                controller.hide();
                widget.onSignOut();
              },
            ),
          ],
        ),
      ],
      builder: (context, controller, _) => showName
          ? FButton(
              variant: FButtonVariant.outline,
              size: FButtonSizeVariant.sm,
              mainAxisSize: MainAxisSize.min,
              semanticsTooltip: 'Account',
              onPress: controller.toggle,
              prefix: Container(
                width: 20,
                height: 20,
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.18),
                  shape: BoxShape.circle,
                ),
                alignment: Alignment.center,
                child: Icon(
                  Icons.person_outline_rounded,
                  color: palette.primary,
                  size: 13,
                ),
              ),
              suffix: const Icon(
                Icons.keyboard_arrow_down_rounded,
                color: Colors.white54,
                size: 15,
              ),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 120),
                child: Text(
                  widget.vaultName,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            )
          : FButton.icon(
              variant: FButtonVariant.outline,
              size: FButtonSizeVariant.xs,
              semanticsTooltip: 'Account',
              semanticsLabel: 'Account',
              onPress: controller.toggle,
              child: const Icon(
                Icons.person_outline_rounded,
                color: Colors.white70,
                size: 16,
              ),
            ),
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

  Future<String?> _promptVaultPassword(
    BuildContext dialogContext,
    ThemePalette palette,
  ) async {
    final controller = TextEditingController();
    final result = await showFDialog<String>(
      context: dialogContext,
      builder: (ctx, style, animation) => FDialog(
        animation: animation,
        constraints: const BoxConstraints(minWidth: 280, maxWidth: 400),
        builder: (ctx, style) => Padding(
          padding: const EdgeInsets.all(22),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                'Verify Vault Password',
                style: style.titleTextStyle.copyWith(fontSize: 16),
              ),
              const SizedBox(height: 12),
              FTextField.password(
                control: FTextFieldControl.managed(controller: controller),
                autofocus: true,
                label: null,
                hint: 'Enter your vault password',
                onSubmit: (_) => Navigator.of(ctx).pop(controller.text),
                prefixBuilder: (context, fieldStyle, _, variants) =>
                    FTextField.prefixIconBuilder(
                  context,
                  fieldStyle,
                  variants,
                  const Icon(Icons.lock_outline, size: 17),
                ),
              ),
              const SizedBox(height: 18),
              Wrap(
                alignment: WrapAlignment.end,
                spacing: 10,
                runSpacing: 8,
                children: [
                  FButton(
                    variant: FButtonVariant.outline,
                    size: FButtonSizeVariant.sm,
                    mainAxisSize: MainAxisSize.min,
                    onPress: () => Navigator.of(ctx).pop(),
                    child: const Text('Cancel'),
                  ),
                  FButton(
                    variant: FButtonVariant.primary,
                    size: FButtonSizeVariant.sm,
                    mainAxisSize: MainAxisSize.min,
                    onPress: () => Navigator.of(ctx).pop(controller.text),
                    child: const Text('Reveal Phrase'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
    controller.dispose();
    return result;
  }

  Future<void> _viewRecoveryPhrase(BuildContext dialogContext) async {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    try {
      String? phrase;
      if (_enabled) {
        final authenticated = await BiometricService.authenticate(
          reason: 'Authenticate to view or export your recovery phrase.',
        );
        if (!authenticated) return;
        phrase = await EqxMultiChainVault.loadUnlockedSeed();
      } else {
        final password = await _promptVaultPassword(dialogContext, palette);
        if (password == null ||
            password.isEmpty ||
            !mounted ||
            !dialogContext.mounted) {
          return;
        }
        phrase = await EqxMultiChainVault.unlockVault(password);
      }

      if (phrase == null || !EqxMultiChainVault.isValidMnemonic(phrase)) {
        throw StateError('No valid recovery phrase is stored on this device.');
      }
      final words =
          phrase.split(RegExp(r'\s+')).where((w) => w.isNotEmpty).toList();
      if (!mounted || !dialogContext.mounted) return;
      await showFDialog<void>(
        context: dialogContext,
        builder: (dialogContext, _, animation) => FDialog(
          animation: animation,
          constraints: const BoxConstraints(minWidth: 280, maxWidth: 400),
          builder: (dialogContext, style) => Padding(
            padding: const EdgeInsets.all(22),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  '12-Word Recovery Phrase',
                  style: style.titleTextStyle.copyWith(fontSize: 17),
                ),
                const SizedBox(height: 8),
                const Text(
                  'Never share these words with anyone. Store them offline.',
                  style: TextStyle(color: Color(0xFFF59E0B), fontSize: 11.5),
                ),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: List.generate(words.length, (i) {
                    return Container(
                      width: 108,
                      padding: const EdgeInsets.symmetric(
                          horizontal: 8, vertical: 7),
                      decoration: BoxDecoration(
                        color: palette.background,
                        borderRadius: BorderRadius.circular(8),
                        border: Border.all(color: palette.border),
                      ),
                      child: Text(
                        '${i + 1}. ${words[i]}',
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 12,
                          fontFamily: 'monospace',
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    );
                  }),
                ),
                const SizedBox(height: 18),
                Wrap(
                  alignment: WrapAlignment.end,
                  spacing: 10,
                  runSpacing: 8,
                  children: [
                    FButton(
                      variant: FButtonVariant.outline,
                      size: FButtonSizeVariant.sm,
                      mainAxisSize: MainAxisSize.min,
                      onPress: () async {
                        await Clipboard.setData(ClipboardData(text: phrase!));
                        if (!mounted || !dialogContext.mounted) return;
                        Navigator.of(dialogContext).pop();
                        ScaffoldMessenger.of(context).showSnackBar(
                          const SnackBar(
                              content: Text('Recovery phrase copied.')),
                        );
                      },
                      child: const Text('Copy / Export'),
                    ),
                    FButton(
                      variant: FButtonVariant.primary,
                      size: FButtonSizeVariant.sm,
                      mainAxisSize: MainAxisSize.min,
                      onPress: () => Navigator.of(dialogContext).pop(),
                      child: const Text('Done'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      );
    } on WalletUnlockException {
      _showError('Incorrect vault password.');
    } catch (error) {
      _showError('Could not open recovery phrase: $error');
    }
  }

  void _showError(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(message),
        backgroundColor: const Color(0xFFF43F5E),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    final isTouch = MediaQuery.sizeOf(context).width < 900;
    return FTheme(
      data: buildEqxForuiTheme(palette, touch: isTouch),
      child: Container(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 24),
        decoration: BoxDecoration(
          color: palette.background,
          borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
          border: Border.all(color: palette.border),
        ),
        child: SafeArea(
          top: false,
          child: Material(
            type: MaterialType.transparency,
            child: Builder(
              builder: (innerContext) => Column(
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
                    'Security & Settings',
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
                    subtitle: Text(
                      _enabled
                          ? 'Requires Biometric Security verification.'
                          : 'Protected by your Vault Password.',
                      style:
                          const TextStyle(color: Colors.white60, fontSize: 12),
                    ),
                    onTap:
                        _loading ? null : () => _viewRecoveryPhrase(innerContext),
                  ),
                ],
              ),
            ),
          ),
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
            borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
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
                  'Choose your wallet\'s signature finish.',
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
      borderRadius: BorderRadius.circular(14),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(14),
        child: Ink(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 13),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(14),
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

class _EqxPostAuthWelcomeScreen extends StatelessWidget {
  const _EqxPostAuthWelcomeScreen({
    required this.vaultName,
    required this.vaultAddress,
    required this.onContinue,
  });

  final String vaultName;
  final String vaultAddress;
  final ValueChanged<int> onContinue;

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        final netConfig = NetworkController.instance.config;
        final netColor = NetworkColors.forNetwork(netConfig.network);
        final shortAddr = vaultAddress.length > 16
            ? '${vaultAddress.substring(0, 8)}...${vaultAddress.substring(vaultAddress.length - 6)}'
            : vaultAddress;

        return Scaffold(
          backgroundColor: palette.background,
          body: Stack(
            children: [
              // Subtle ambient glow
              Positioned(
                top: -120,
                left: 0,
                right: 0,
                child: Center(
                  child: Container(
                    width: 420,
                    height: 260,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      gradient: RadialGradient(
                        colors: [
                          palette.primary.withValues(alpha: 0.16),
                          Colors.transparent,
                        ],
                      ),
                    ),
                  ),
                ),
              ),
              SafeArea(
                child: Center(
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.all(24),
                    child: TweenAnimationBuilder<double>(
                      tween: Tween<double>(begin: 0.0, end: 1.0),
                      duration: const Duration(milliseconds: 360),
                      curve: Curves.easeOutCubic,
                      builder: (context, value, child) {
                        return Opacity(
                          opacity: value,
                          child: Transform.translate(
                            offset: Offset(0, (1 - value) * 16),
                            child: child,
                          ),
                        );
                      },
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 440),
                        child: FCard(
                          clipBehavior: Clip.antiAlias,
                          style: FCardStyleDelta.delta(
                            decoration: DecorationDelta.value(
                              BoxDecoration(
                                color: palette.surface,
                                borderRadius: BorderRadius.circular(20),
                                border: Border.all(color: palette.border),
                              ),
                            ),
                          ),
                          child: Padding(
                            padding: const EdgeInsets.all(28),
                            child: Column(
                              mainAxisSize: MainAxisSize.min,
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                              Center(
                                child: Stack(
                                  clipBehavior: Clip.none,
                                  children: [
                                    Container(
                                      width: 68,
                                      height: 68,
                                      decoration: BoxDecoration(
                                        color: palette.raisedSurface,
                                        borderRadius: BorderRadius.circular(18),
                                        border: Border.all(
                                          color: palette.primary
                                              .withValues(alpha: 0.55),
                                          width: 1.4,
                                        ),
                                        boxShadow: [
                                          BoxShadow(
                                            color: palette.primary
                                                .withValues(alpha: 0.18),
                                            blurRadius: 24,
                                          ),
                                        ],
                                      ),
                                      alignment: Alignment.center,
                                      child: Text(
                                        'EQX',
                                        style: TextStyle(
                                          color: palette.primary,
                                          fontWeight: FontWeight.w900,
                                          fontSize: 21,
                                          letterSpacing: 1.2,
                                        ),
                                      ),
                                    ),
                                    Positioned(
                                      right: -5,
                                      bottom: -5,
                                      child: Container(
                                        width: 24,
                                        height: 24,
                                        decoration: BoxDecoration(
                                          color: palette.primary,
                                          shape: BoxShape.circle,
                                          border: Border.all(
                                            color: palette.surface,
                                            width: 2.5,
                                          ),
                                        ),
                                        child: Icon(
                                          Icons.check_rounded,
                                          color: palette.onPrimary,
                                          size: 13,
                                        ),
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              const SizedBox(height: 18),
                              Center(
                                child: FBadge(
                                  variant: FBadgeVariant.outline,
                                  style: FBadgeStyleDelta.delta(
                                    decoration: DecorationDelta.value(
                                      BoxDecoration(
                                        color: netColor.withValues(alpha: 0.12),
                                        borderRadius:
                                            BorderRadius.circular(999),
                                        border: Border.all(
                                          color:
                                              netColor.withValues(alpha: 0.38),
                                        ),
                                      ),
                                    ),
                                  ),
                                  child: Row(
                                    mainAxisSize: MainAxisSize.min,
                                    children: [
                                      Container(
                                        width: 6,
                                        height: 6,
                                        decoration: BoxDecoration(
                                          color: netColor,
                                          shape: BoxShape.circle,
                                        ),
                                      ),
                                      const SizedBox(width: 6),
                                      Text(
                                        netConfig.isTestnet
                                            ? 'VAULT UNLOCKED • TESTNET'
                                            : 'VAULT UNLOCKED • MAINNET',
                                        style: TextStyle(
                                          color: netColor,
                                          fontSize: 10,
                                          fontWeight: FontWeight.w700,
                                          letterSpacing: 0.7,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                              const SizedBox(height: 16),
                              const Text(
                                'Welcome to Equinox',
                                textAlign: TextAlign.center,
                                style: TextStyle(
                                  color: Colors.white,
                                  fontSize: 24,
                                  fontWeight: FontWeight.w800,
                                  letterSpacing: -0.4,
                                ),
                              ),
                              const SizedBox(height: 6),
                              Text(
                                vaultName,
                                textAlign: TextAlign.center,
                                style: TextStyle(
                                  color: palette.primary,
                                  fontSize: 14,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                              if (shortAddr.isNotEmpty) ...[
                                const SizedBox(height: 8),
                                Center(
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(
                                        horizontal: 10, vertical: 4),
                                    decoration: BoxDecoration(
                                      color: palette.background,
                                      borderRadius: BorderRadius.circular(8),
                                      border: Border.all(color: palette.border),
                                    ),
                                    child: Text(
                                      shortAddr,
                                      style: const TextStyle(
                                        color: Color(0xFFA1A1AA),
                                        fontSize: 11.5,
                                        fontFamily: 'monospace',
                                      ),
                                    ),
                                  ),
                                ),
                              ],
                              const SizedBox(height: 18),
                              Wrap(
                                alignment: WrapAlignment.center,
                                spacing: 8,
                                runSpacing: 8,
                                children: [
                                  _statusChip(palette, Icons.lock_open_rounded,
                                      'Vault Ready'),
                                  _statusChip(palette, Icons.show_chart_rounded,
                                      'Live Markets'),
                                  _statusChip(palette, Icons.hub_outlined,
                                      'Multi-Chain'),
                                ],
                              ),
                              const SizedBox(height: 24),
                              FButton(
                                variant: FButtonVariant.primary,
                                size: FButtonSizeVariant.lg,
                                onPress: () => onContinue(0),
                                prefix: const Icon(Icons.arrow_forward_rounded,
                                    size: 18),
                                child: const Flexible(
                                  child: Text(
                                    'Enter Dashboard',
                                    textAlign: TextAlign.center,
                                    style: TextStyle(
                                      fontSize: 14,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                ),
                              ),
                              const SizedBox(height: 10),
                              FButton(
                                variant: FButtonVariant.outline,
                                size: FButtonSizeVariant.lg,
                                onPress: () => onContinue(2),
                                prefix: const Icon(
                                    Icons.candlestick_chart_rounded,
                                    size: 18),
                                child: const Flexible(
                                  child: Text(
                                    'Open Markets Terminal',
                                    textAlign: TextAlign.center,
                                    style: TextStyle(
                                      fontSize: 13.5,
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                ),
                              ),
                              const SizedBox(height: 14),
                              const Text(
                                'Tip: Hover or slide from the left edge anytime to open the navigation drawer.',
                                textAlign: TextAlign.center,
                                style: TextStyle(
                                  color: Color(0xFF71717A),
                                  fontSize: 11,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _statusChip(ThemePalette palette, IconData icon, String label) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: palette.background,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: palette.border),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, color: palette.primary, size: 13),
          const SizedBox(width: 5),
          Text(
            label,
            style: const TextStyle(
              color: Color(0xFFD4D4D8),
              fontSize: 11,
              fontWeight: FontWeight.w500,
            ),
          ),
        ],
      ),
    );
  }
}