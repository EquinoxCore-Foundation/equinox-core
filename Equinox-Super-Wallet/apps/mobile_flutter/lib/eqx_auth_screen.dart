import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:forui/forui.dart';
import 'eqx_multichain_vault.dart';
import 'services/multichain_wallet_service.dart';
import 'services/network_controller.dart';
import 'services/social_auth_service.dart';
import 'services/theme_controller.dart';

enum _AuthStep {
  welcome,
  unlock,
  createCredentials,
  createBackup,
  importWallet,
}

class EqxAuthScreen extends StatefulWidget {
  final void Function(String vaultName, String address) onAuthenticated;
  final SocialAuthService socialAuthService;

  const EqxAuthScreen({
    super.key,
    required this.onAuthenticated,
    this.socialAuthService = const SocialAuthService(),
  });

  @override
  State<EqxAuthScreen> createState() => _EqxAuthScreenState();
}

class _EqxAuthScreenState extends State<EqxAuthScreen> {
  SocialAuthService get _socialAuthService => widget.socialAuthService;

  _AuthStep _step = _AuthStep.welcome;
  bool _hasExistingVault = false;
  bool _socialBusy = false;
  bool _walletBusy = false;
  bool _obscurePassword = true;
  bool _obscureConfirm = true;
  SocialAuthProvider? _pendingProvider;

  final TextEditingController _nameCtrl =
      TextEditingController(text: 'Main Sovereign Vault');
  final TextEditingController _passwordCtrl = TextEditingController();
  final TextEditingController _confirmPasswordCtrl = TextEditingController();
  final TextEditingController _seedCtrl = TextEditingController();

  // Ephemeral mnemonic state: ONLY created after Step 1 (Name + Password)
  String _generatedSeed = '';
  bool _seedRevealed = false;
  bool _backupAcknowledged = false;
  List<int> _verifyIndices = [];
  List<String> _verifyOptions = [];
  List<String> _selectedVerifyWords = [];
  String? _error;

  @override
  void initState() {
    super.initState();
    _detectExistingVault();
  }

  Future<void> _detectExistingVault() async {
    try {
      final exists = await EqxMultiChainVault.hasEncryptedVault();
      if (!mounted) return;
      setState(() {
        _hasExistingVault = exists;
        if (exists && _step == _AuthStep.welcome) {
          _step = _AuthStep.unlock;
        }
      });
    } on WalletStorageException catch (error) {
      final cause = error.cause;
      if (cause is MissingPluginException || cause is UnimplementedError) {
        return;
      }
      if (!mounted) return;
      setState(() => _error = 'Secure storage check failed: ${error.message}');
    } on MissingPluginException {
      // Secure storage plugin is unavailable in headless widget tests.
    } on UnimplementedError {
      // Secure storage plugin is unimplemented on this platform.
    } on Object catch (error) {
      if (!mounted) return;
      setState(() => _error = 'Secure storage check failed: $error');
    }
  }

  void _clearTransientSeed() {
    _generatedSeed = '';
    _seedRevealed = false;
    _backupAcknowledged = false;
    _verifyIndices = [];
    _verifyOptions = [];
    _selectedVerifyWords = [];
  }

  void _goToStep(_AuthStep next) {
    final stayingInCreateFlow =
        (_step == _AuthStep.createCredentials &&
            next == _AuthStep.createBackup) ||
        (_step == _AuthStep.createBackup &&
            next == _AuthStep.createCredentials);
    setState(() {
      if (next != _AuthStep.createBackup) {
        _clearTransientSeed();
      }
      if (!stayingInCreateFlow) {
        _passwordCtrl.clear();
        _confirmPasswordCtrl.clear();
        _seedCtrl.clear();
      }
      _error = null;
      _step = next;
    });
  }

  void _generateFreshSeedAndQuiz() {
    final seed = EqxMultiChainVault.generateNewMnemonic();
    final words =
        seed.split(RegExp(r'\s+')).where((w) => w.isNotEmpty).toList();
    final rng = Random.secure();
    final indices = List<int>.generate(words.length, (i) => i)..shuffle(rng);
    final targetIndices = indices.take(2).toList()..sort();

    final optionSet = <String>{
      for (final idx in targetIndices) words[idx],
    };
    for (final idx in indices.skip(2)) {
      if (optionSet.length >= 6) break;
      optionSet.add(words[idx]);
    }
    final shuffledOptions = optionSet.toList()..shuffle(rng);

    _generatedSeed = seed;
    _seedRevealed = false;
    _backupAcknowledged = false;
    _verifyIndices = targetIndices;
    _verifyOptions = shuffledOptions;
    _selectedVerifyWords = [];
  }

  void _proceedToSeedStep() {
    final password = _passwordCtrl.text;
    if (password.length < 8) {
      setState(() => _error = 'Password must be at least 8 characters');
      return;
    }
    if (password != _confirmPasswordCtrl.text) {
      setState(() => _error = 'Passwords do not match');
      return;
    }
    setState(() {
      _error = null;
      _generateFreshSeedAndQuiz();
      _step = _AuthStep.createBackup;
    });
  }

  bool get _isQuizPassed {
    if (_verifyIndices.length != 2 || _selectedVerifyWords.length != 2) {
      return false;
    }
    final words =
        _generatedSeed.split(RegExp(r'\s+')).where((w) => w.isNotEmpty).toList();
    if (words.length < 12) return false;
    return _selectedVerifyWords[0] == words[_verifyIndices[0]] &&
        _selectedVerifyWords[1] == words[_verifyIndices[1]];
  }

  bool get _isQuizWrong =>
      _selectedVerifyWords.length == 2 && !_isQuizPassed;

  void _toggleVerifyWord(String word) {
    setState(() {
      if (_selectedVerifyWords.contains(word)) {
        _selectedVerifyWords.remove(word);
      } else if (_selectedVerifyWords.length < 2) {
        _selectedVerifyWords.add(word);
      }
      _error = null;
    });
  }

  Future<void> _copySeedPhrase() async {
    if (_generatedSeed.isEmpty) return;
    await Clipboard.setData(ClipboardData(text: _generatedSeed));
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      const SnackBar(
        content: Text(
          'Recovery phrase copied. Write it down offline and clear clipboard.',
        ),
        duration: Duration(seconds: 3),
      ),
    );
  }

  Future<bool?> _confirmReplaceVault(
    BuildContext dialogContext,
    ThemePalette palette,
  ) {
    return showFDialog<bool>(
      context: dialogContext,
      builder: (context, style, animation) => FDialog(
        animation: animation,
        constraints: const BoxConstraints(minWidth: 280, maxWidth: 400),
        builder: (context, style) => Padding(
          padding: const EdgeInsets.all(22),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Container(
                    width: 34,
                    height: 34,
                    decoration: BoxDecoration(
                      color: const Color(0xFFF43F5E).withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(9),
                      border: Border.all(
                        color: const Color(0xFFF43F5E).withValues(alpha: 0.35),
                      ),
                    ),
                    child: const Icon(
                      Icons.warning_amber_rounded,
                      color: Color(0xFFF43F5E),
                      size: 18,
                    ),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Text(
                      'Replace wallet on this device?',
                      style: style.titleTextStyle.copyWith(fontSize: 16),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Text(
                'This will replace the encrypted wallet currently stored on this device. '
                'Make sure you have backed up your previous recovery phrase first.',
                style: style.bodyTextStyle.copyWith(fontSize: 13, height: 1.45),
              ),
              const SizedBox(height: 20),
              Wrap(
                alignment: WrapAlignment.end,
                spacing: 10,
                runSpacing: 8,
                children: [
                  FButton(
                    variant: FButtonVariant.outline,
                    size: FButtonSizeVariant.sm,
                    mainAxisSize: MainAxisSize.min,
                    onPress: () => Navigator.pop(context, false),
                    child: const Text('Cancel'),
                  ),
                  FButton(
                    variant: FButtonVariant.destructive,
                    size: FButtonSizeVariant.sm,
                    mainAxisSize: MainAxisSize.min,
                    onPress: () => Navigator.pop(context, true),
                    child: const Text('Replace Wallet'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _submitUnlock() async {
    final password = _passwordCtrl.text;
    if (password.length < 8) {
      setState(() => _error = 'Password must be at least 8 characters');
      return;
    }
    setState(() {
      _walletBusy = true;
      _error = null;
    });
    await Future<void>.delayed(const Duration(milliseconds: 16));
    try {
      final mnemonic = await EqxMultiChainVault.unlockVault(password);
      final addresses = await EqxMultiChainVault.deriveAddresses(mnemonic);
      if (!mounted) return;
      HapticFeedback.mediumImpact();
      widget.onAuthenticated('Main Sovereign Vault', addresses.eqxAddress);
    } on WalletUnlockException {
      if (mounted) setState(() => _error = 'Incorrect vault password');
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Unlock failed: $error');
    } finally {
      if (mounted) setState(() => _walletBusy = false);
    }
  }

  Future<void> _submitCreate(
    BuildContext dialogContext,
    ThemePalette palette,
  ) async {
    if (!_seedRevealed || !_isQuizPassed || !_backupAcknowledged) {
      setState(
        () => _error =
            'Reveal your phrase, verify the 2 requested words, and confirm backup.',
      );
      return;
    }
    setState(() {
      _walletBusy = true;
      _error = null;
    });
    try {
      final hasExisting = await EqxMultiChainVault.hasEncryptedVault();
      if (!mounted || !dialogContext.mounted) return;
      if (hasExisting) {
        final replace = await _confirmReplaceVault(dialogContext, palette);
        if (replace != true || !mounted) return;
      }

      final mnemonic = _generatedSeed;
      final password = _passwordCtrl.text;
      await EqxMultiChainVault.createVault(
        mnemonic: mnemonic,
        password: password,
        replaceExisting: hasExisting,
      );
      final addresses = await EqxMultiChainVault.deriveAddresses(mnemonic);
      if (!mounted) return;
      final vaultName = _nameCtrl.text.trim().isEmpty
          ? 'Sovereign Vault'
          : _nameCtrl.text.trim();
      _clearTransientSeed();
      HapticFeedback.mediumImpact();
      widget.onAuthenticated(vaultName, addresses.eqxAddress);
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Wallet creation failed: $error');
    } finally {
      if (mounted) setState(() => _walletBusy = false);
    }
  }

  Future<void> _submitImport(
    BuildContext dialogContext,
    ThemePalette palette,
  ) async {
    final phrase = EqxMultiChainVault.normalizeMnemonic(_seedCtrl.text);
    if (!EqxMultiChainVault.isValidMnemonic(phrase)) {
      setState(() => _error = 'Invalid 12-word BIP-39 recovery phrase');
      return;
    }
    final password = _passwordCtrl.text;
    if (password.length < 8) {
      setState(() => _error = 'Password must be at least 8 characters');
      return;
    }
    if (password != _confirmPasswordCtrl.text) {
      setState(() => _error = 'Passwords do not match');
      return;
    }

    setState(() {
      _walletBusy = true;
      _error = null;
    });
    try {
      final hasExisting = await EqxMultiChainVault.hasEncryptedVault();
      if (!mounted || !dialogContext.mounted) return;
      if (hasExisting) {
        final replace = await _confirmReplaceVault(dialogContext, palette);
        if (replace != true || !mounted) return;
      }
      await EqxMultiChainVault.createVault(
        mnemonic: phrase,
        password: password,
        replaceExisting: true,
      );
      final addresses = await EqxMultiChainVault.deriveAddresses(phrase);
      if (!mounted) return;
      HapticFeedback.mediumImpact();
      widget.onAuthenticated('Main Sovereign Vault', addresses.eqxAddress);
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Import failed: $error');
    } finally {
      if (mounted) setState(() => _walletBusy = false);
    }
  }

  Future<void> _completeSocialAuth(SocialAuthResult result) async {
    final mnemonic = result.mnemonic;
    if (mnemonic == null || mnemonic.isEmpty) {
      throw StateError('Social authentication did not return a vault seed.');
    }
    EqxMultiChainVault.unlockEphemeralSession(mnemonic);
    final addresses = await EqxMultiChainVault.deriveAddresses(
      mnemonic,
      networkConfig: NetworkController.instance.config,
    );
    if (!mounted) return;
    HapticFeedback.mediumImpact();
    widget.onAuthenticated(result.vaultName, addresses.eqxAddress);
  }

  Future<void> _signInWithProvider(SocialAuthProvider provider) async {
    if (_socialBusy) return;
    setState(() {
      _socialBusy = true;
      _pendingProvider = provider;
      _error = null;
    });
    try {
      final result = await _socialAuthService.signInWithProvider(provider);
      if (!mounted) return;
      await _completeSocialAuth(result);
    } on Object catch (error, stackTrace) {
      debugPrint(
        '[EquinoxAuth][${provider.name}] Social sign-in failed: $error\n$stackTrace',
      );
      final cleanMsg = error
          .toString()
          .replaceFirst(RegExp(r'^(Bad state|FormatException):\s*'), '');
      final label = provider == SocialAuthProvider.google
          ? 'Google sign-in failed'
          : 'Social sign-in failed';
      if (mounted) setState(() => _error = '$label: $cleanMsg');
    } finally {
      if (mounted) {
        setState(() {
          _socialBusy = false;
          _pendingProvider = null;
        });
      }
    }
  }

  Future<void> _signInWithPhone(
    BuildContext dialogContext,
    ThemePalette palette,
  ) async {
    if (_socialBusy) return;
    setState(() {
      _socialBusy = true;
      _pendingProvider = SocialAuthProvider.phone;
      _error = null;
    });
    try {
      final phoneNumber = await showFDialog<String>(
        context: dialogContext,
        builder: (context, _, animation) => _AuthInputDialog(
          palette: palette,
          animation: animation,
          title: 'Continue with Phone',
          fieldKey: const ValueKey('social-phone-input'),
          hint: 'Phone number with country code',
          icon: Icons.phone_outlined,
          keyboardType: TextInputType.phone,
          buttonLabel: 'Send code',
          note: _socialAuthService.testMode
              ? 'Test mode: no SMS will be sent.'
              : null,
        ),
      );
      if (phoneNumber == null || !mounted || !dialogContext.mounted) return;
      await _socialAuthService.requestPhoneOtp(phoneNumber);
      if (!mounted || !dialogContext.mounted) return;
      final otp = await showFDialog<String>(
        context: dialogContext,
        builder: (context, _, animation) => _AuthInputDialog(
          palette: palette,
          animation: animation,
          title: 'Verify Phone',
          fieldKey: const ValueKey('social-otp-input'),
          hint: '6-digit OTP',
          icon: Icons.lock_outline,
          keyboardType: TextInputType.number,
          buttonLabel: 'Verify & Continue',
          description: 'Verification code for $phoneNumber',
          note: _socialAuthService.testMode ? 'Test code: 123456' : null,
          maxLength: 6,
        ),
      );
      if (otp == null || !mounted) return;
      final result = await _socialAuthService.verifyPhoneOtp(
        phoneNumber: phoneNumber,
        otp: otp,
      );
      if (!mounted) return;
      await _completeSocialAuth(result);
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Phone sign-in failed: $error');
    } finally {
      if (mounted) {
        setState(() {
          _socialBusy = false;
          _pendingProvider = null;
        });
      }
    }
  }

  @override
  void dispose() {
    _clearTransientSeed();
    _nameCtrl.dispose();
    _passwordCtrl.dispose();
    _confirmPasswordCtrl.dispose();
    _seedCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final isTouch = MediaQuery.sizeOf(context).width < 900;
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        return FTheme(
          data: buildEqxForuiTheme(palette, touch: isTouch),
          child: Scaffold(
            backgroundColor: palette.background,
            body: Stack(
              children: [
                // Subtle pro exchange terminal ambient glow
                Positioned(
                  top: -140,
                  left: 0,
                  right: 0,
                  child: IgnorePointer(
                    child: Center(
                      child: Container(
                        width: 460,
                        height: 280,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          gradient: RadialGradient(
                            colors: [
                              palette.primary.withValues(alpha: 0.14),
                              Colors.transparent,
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
                SafeArea(
                  child: Center(
                    child: SingleChildScrollView(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 20,
                        vertical: 28,
                      ),
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 428),
                        child: FCard(
                          clipBehavior: Clip.antiAlias,
                          style: FCardStyleDelta.delta(
                            decoration: DecorationDelta.value(
                              BoxDecoration(
                                color: palette.surface,
                                borderRadius: BorderRadius.circular(18),
                                border: Border.all(color: palette.border),
                                boxShadow: [
                                  BoxShadow(
                                    color: Colors.black.withValues(alpha: 0.45),
                                    blurRadius: 28,
                                    offset: const Offset(0, 12),
                                  ),
                                ],
                              ),
                            ),
                          ),
                          child: Padding(
                            padding: const EdgeInsets.all(24),
                            child: Builder(
                              builder: (themeContext) => AnimatedSwitcher(
                                duration: const Duration(milliseconds: 220),
                                child: switch (_step) {
                                  _AuthStep.welcome =>
                                    _buildWelcomeView(themeContext, palette),
                                  _AuthStep.unlock =>
                                    _buildUnlockView(palette),
                                  _AuthStep.createCredentials =>
                                    _buildCreateCredentialsView(palette),
                                  _AuthStep.createBackup =>
                                    _buildCreateBackupView(themeContext, palette),
                                  _AuthStep.importWallet =>
                                    _buildImportView(themeContext, palette),
                                },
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
          ),
        );
      },
    );
  }

  Widget _buildBrandHeader(ThemePalette palette, {String? subtitle}) {
    return Column(
      children: [
        Container(
          width: 58,
          height: 58,
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: [
                palette.primary.withValues(alpha: 0.20),
                palette.raisedSurface,
              ],
            ),
            borderRadius: BorderRadius.circular(15),
            border: Border.all(
              color: palette.primary.withValues(alpha: 0.50),
              width: 1.2,
            ),
            boxShadow: [
              BoxShadow(
                color: palette.primary.withValues(alpha: 0.14),
                blurRadius: 18,
              ),
            ],
          ),
          alignment: Alignment.center,
          child: Text(
            'EQX',
            style: TextStyle(
              color: palette.primary,
              fontWeight: FontWeight.w900,
              fontSize: 18,
              letterSpacing: 1.2,
            ),
          ),
        ),
        const SizedBox(height: 14),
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
              const SizedBox(width: 6),
              const Text(
                'PRO VAULT TERMINAL',
                style: TextStyle(
                  fontSize: 10,
                  fontWeight: FontWeight.w700,
                  letterSpacing: 0.9,
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        const Text(
          'Equinox Super-Wallet',
          textAlign: TextAlign.center,
          style: TextStyle(
            color: Colors.white,
            fontSize: 22,
            fontWeight: FontWeight.w800,
            letterSpacing: -0.4,
          ),
        ),
        const SizedBox(height: 6),
        Text(
          subtitle ?? 'Non-Custodial Layer-1 Vault • Argon2id PoW',
          textAlign: TextAlign.center,
          style: const TextStyle(color: Color(0xFFA1A1AA), fontSize: 12.5),
        ),
      ],
    );
  }

  Widget _buildStepHeader({
    required ThemePalette palette,
    required String title,
    required String subtitle,
    required VoidCallback onBack,
    String? badge,
  }) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            FButton.icon(
              variant: FButtonVariant.outline,
              size: FButtonSizeVariant.sm,
              semanticsLabel: 'Back',
              onPress: onBack,
              child: const Icon(FLucideIcons.arrowLeft, size: 16),
            ),
            const Spacer(),
            if (badge != null)
              FBadge(
                variant: FBadgeVariant.secondary,
                style: FBadgeStyleDelta.delta(
                  decoration: DecorationDelta.value(
                    BoxDecoration(
                      color: palette.primary.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(999),
                      border: Border.all(
                        color: palette.primary.withValues(alpha: 0.35),
                      ),
                    ),
                  ),
                  labelTextStyle: TextStyleDelta.delta(
                    color: palette.primary,
                    fontSize: 11,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                child: Text(badge),
              ),
          ],
        ),
        const SizedBox(height: 16),
        Text(
          title,
          style: const TextStyle(
            color: Colors.white,
            fontSize: 19,
            fontWeight: FontWeight.w700,
            letterSpacing: -0.2,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          subtitle,
          style: const TextStyle(color: Color(0xFFA1A1AA), fontSize: 13),
        ),
      ],
    );
  }

  Widget _buildPasswordField({
    required Key fieldKey,
    required TextEditingController controller,
    required String label,
    required String hint,
    required bool obscure,
    required ValueChanged<bool> onObscureChange,
    TextInputAction textInputAction = TextInputAction.next,
    ValueChanged<String>? onSubmit,
  }) {
    return FTextField.password(
      key: fieldKey,
      control: FTextFieldControl.managed(controller: controller),
      obscureTextControl: FObscureTextControl.lifted(
        value: obscure,
        onChange: onObscureChange,
      ),
      label: Text(label),
      hint: hint,
      textInputAction: textInputAction,
      onSubmit: onSubmit,
      prefixBuilder: (context, style, _, variants) => FTextField.prefixIconBuilder(
        context,
        style,
        variants,
        const Icon(Icons.lock_outline, size: 17),
      ),
    );
  }

  Widget _btnLabel(String text, {TextStyle? style}) {
    return Flexible(
      child: Text(
        text,
        textAlign: TextAlign.center,
        style: style,
      ),
    );
  }

  Widget _buildWelcomeView(BuildContext themeContext, ThemePalette palette) {
    return Column(
      key: const ValueKey('step-welcome'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildBrandHeader(palette),
        const SizedBox(height: 18),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: [
            _featurePill(palette, Icons.shield_outlined, 'Self-Custody'),
            _featurePill(palette, Icons.lock_outline, 'Encrypted Vault'),
            _featurePill(palette, Icons.hub_outlined, 'Multi-Chain'),
          ],
        ),
        const SizedBox(height: 26),
        FButton(
          variant: FButtonVariant.primary,
          size: FButtonSizeVariant.lg,
          onPress: () => _goToStep(_AuthStep.createCredentials),
          prefix: const Icon(Icons.add_circle_outline_rounded, size: 18),
          child: _btnLabel(
            'Create New Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
        const SizedBox(height: 10),
        FButton(
          variant: FButtonVariant.outline,
          size: FButtonSizeVariant.lg,
          onPress: () => _goToStep(_AuthStep.importWallet),
          prefix: const Icon(Icons.key_outlined, size: 18),
          child: _btnLabel(
            'Import Existing Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
          ),
        ),
        if (_hasExistingVault) ...[
          const SizedBox(height: 10),
          FButton(
            variant: FButtonVariant.ghost,
            size: FButtonSizeVariant.sm,
            onPress: () => _goToStep(_AuthStep.unlock),
            prefix: Icon(Icons.lock_open_rounded, size: 15, color: palette.primary),
            child: _btnLabel(
              'Unlock existing vault on this device',
              style: TextStyle(
                color: palette.primary,
                fontSize: 13,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
        ],
        if (_socialAuthService.isGoogleAvailable ||
            _socialAuthService.testMode) ...[
          const SizedBox(height: 20),
          Row(
            children: [
              const Expanded(child: FDivider()),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 10),
                child: Text(
                  _socialAuthService.isGoogleConfigured
                      ? 'QUICK SOCIAL SIGN-IN'
                      : 'TEST MODE QUICK SIGN-IN',
                  style: const TextStyle(
                    color: Color(0xFF71717A),
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.8,
                  ),
                ),
              ),
              const Expanded(child: FDivider()),
            ],
          ),
          if (_socialAuthService.isGoogleAvailable) ...[
            const SizedBox(height: 12),
            _buildGoogleSignInButton(palette),
          ],
          if (_socialAuthService.testMode) ...[
            const SizedBox(height: 8),
            _debugSocialButton(
              palette: palette,
              label: 'Continue with Phone (OTP)',
              provider: SocialAuthProvider.phone,
              icon: const Icon(
                Icons.sms_outlined,
                color: Color(0xFF34D399),
                size: 18,
              ),
              onTap: () => _signInWithPhone(themeContext, palette),
            ),
          ],
        ],
        if (_error != null) _buildErrorBanner(_error!),
      ],
    );
  }

  Widget _buildUnlockView(ThemePalette palette) {
    return Column(
      key: const ValueKey('step-unlock'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildBrandHeader(
          palette,
          subtitle: 'Enter your vault password to unlock',
        ),
        const SizedBox(height: 22),
        _buildPasswordField(
          fieldKey: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          label: 'Vault Password',
          hint: 'Vault Password (min 8 characters)',
          obscure: _obscurePassword,
          onObscureChange: (v) => setState(() => _obscurePassword = v),
          textInputAction: TextInputAction.done,
          onSubmit: (_) => _walletBusy ? null : _submitUnlock(),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 18),
        FButton(
          variant: FButtonVariant.primary,
          size: FButtonSizeVariant.lg,
          onPress: _walletBusy ? null : _submitUnlock,
          prefix: _walletBusy
              ? const FCircularProgress(size: FCircularProgressSizeVariant.xs)
              : const Icon(Icons.lock_open_rounded, size: 17),
          child: _btnLabel(
            _walletBusy ? 'Unlocking Vault...' : 'Unlock Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
        const SizedBox(height: 18),
        const FDivider(),
        if (_socialAuthService.isGoogleAvailable) ...[
          const SizedBox(height: 12),
          _buildGoogleSignInButton(palette),
        ],
        const SizedBox(height: 10),
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          spacing: 8,
          runSpacing: 4,
          children: [
            FButton(
              variant: FButtonVariant.ghost,
              size: FButtonSizeVariant.sm,
              mainAxisSize: MainAxisSize.min,
              onPress: () => _goToStep(_AuthStep.createCredentials),
              child: const Text(
                'Create New Wallet',
                style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 12),
              ),
            ),
            FButton(
              variant: FButtonVariant.ghost,
              size: FButtonSizeVariant.sm,
              mainAxisSize: MainAxisSize.min,
              onPress: () => _goToStep(_AuthStep.importWallet),
              child: Text(
                'Import 12-Word Seed',
                style: TextStyle(
                  color: palette.primary,
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildCreateCredentialsView(ThemePalette palette) {
    return Column(
      key: const ValueKey('step-create-credentials'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildStepHeader(
          palette: palette,
          title: 'Set Up Your Vault',
          subtitle: 'Choose a wallet name and an encryption password first.',
          badge: 'Step 1 of 2',
          onBack: () =>
              _goToStep(_hasExistingVault ? _AuthStep.unlock : _AuthStep.welcome),
        ),
        const SizedBox(height: 20),
        FTextField(
          control: FTextFieldControl.managed(controller: _nameCtrl),
          label: const Text('Vault Name'),
          hint: 'Vault Name (e.g. Personal Vault)',
          textInputAction: TextInputAction.next,
          prefixBuilder: (context, style, variants) =>
              FTextField.prefixIconBuilder(
            context,
            style,
            variants,
            const Icon(Icons.account_balance_wallet_outlined, size: 17),
          ),
        ),
        const SizedBox(height: 12),
        _buildPasswordField(
          fieldKey: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          label: 'Vault Password',
          hint: 'Vault Password (min 8 characters)',
          obscure: _obscurePassword,
          onObscureChange: (v) => setState(() => _obscurePassword = v),
        ),
        const SizedBox(height: 12),
        _buildPasswordField(
          fieldKey: const ValueKey('wallet-password-confirm'),
          controller: _confirmPasswordCtrl,
          label: 'Confirm Password',
          hint: 'Confirm Vault Password',
          obscure: _obscureConfirm,
          onObscureChange: (v) => setState(() => _obscureConfirm = v),
          textInputAction: TextInputAction.done,
          onSubmit: (_) => _proceedToSeedStep(),
        ),
        const SizedBox(height: 14),
        FAlert(
          variant: FAlertVariant.primary,
          icon: const Icon(FLucideIcons.eyeClosed, size: 16),
          title: const Text('Zero-Knowledge Seed Generation'),
          subtitle: const Text(
            'Your 12-word recovery phrase will be generated on the next '
            'step and kept hidden until you reveal it.',
          ),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 20),
        FButton(
          variant: FButtonVariant.primary,
          size: FButtonSizeVariant.lg,
          onPress: _proceedToSeedStep,
          suffix: const Icon(Icons.arrow_forward_rounded, size: 18),
          child: _btnLabel(
            'Continue & Generate Seed',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildCreateBackupView(
    BuildContext themeContext,
    ThemePalette palette,
  ) {
    final words =
        _generatedSeed.split(RegExp(r'\s+')).where((w) => w.isNotEmpty).toList();
    final canSubmit = !_walletBusy &&
        _seedRevealed &&
        _isQuizPassed &&
        _backupAcknowledged;

    return Column(
      key: const ValueKey('step-create-backup'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildStepHeader(
          palette: palette,
          title: 'Secret Recovery Phrase',
          subtitle: 'Write these 12 words in order and store them offline.',
          badge: 'Step 2 of 2',
          onBack: () => _goToStep(_AuthStep.createCredentials),
        ),
        const SizedBox(height: 16),
        Container(
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
            color: palette.raisedSurface,
            borderRadius: BorderRadius.circular(12),
            border: Border.all(
              color: _seedRevealed
                  ? palette.primary.withValues(alpha: 0.45)
                  : palette.border,
            ),
          ),
          child: !_seedRevealed
              ? Padding(
                  padding: const EdgeInsets.symmetric(vertical: 22),
                  child: Column(
                    children: [
                      Icon(
                        Icons.lock_person_outlined,
                        color: palette.primary,
                        size: 32,
                      ),
                      const SizedBox(height: 10),
                      const Text(
                        'Recovery Phrase Hidden',
                        style: TextStyle(
                          color: Colors.white,
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(height: 4),
                      const Text(
                        'Make sure nobody is viewing your screen before revealing.',
                        textAlign: TextAlign.center,
                        style:
                            TextStyle(color: Color(0xFFA1A1AA), fontSize: 12),
                      ),
                      const SizedBox(height: 14),
                      FButton(
                        variant: FButtonVariant.outline,
                        size: FButtonSizeVariant.sm,
                        mainAxisSize: MainAxisSize.min,
                        onPress: () => setState(() => _seedRevealed = true),
                        prefix: const Icon(FLucideIcons.eye, size: 15),
                        child: _btnLabel('Tap to Reveal 12-Word Phrase'),
                      ),
                    ],
                  ),
                )
              : Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    GridView.builder(
                      shrinkWrap: true,
                      physics: const NeverScrollableScrollPhysics(),
                      itemCount: words.length,
                      gridDelegate:
                          const SliverGridDelegateWithFixedCrossAxisCount(
                        crossAxisCount: 3,
                        mainAxisSpacing: 8,
                        crossAxisSpacing: 8,
                        childAspectRatio: 2.55,
                      ),
                      itemBuilder: (context, index) {
                        return Container(
                          padding: const EdgeInsets.symmetric(horizontal: 8),
                          decoration: BoxDecoration(
                            color: palette.background,
                            borderRadius: BorderRadius.circular(8),
                            border: Border.all(color: palette.border),
                          ),
                          alignment: Alignment.centerLeft,
                          child: Row(
                            children: [
                              Text(
                                '${index + 1}.',
                                style: const TextStyle(
                                  color: Color(0xFF71717A),
                                  fontSize: 11,
                                  fontFamily: 'monospace',
                                ),
                              ),
                              const SizedBox(width: 4),
                              Expanded(
                                child: Text(
                                  words[index],
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    color: Colors.white,
                                    fontSize: 12,
                                    fontWeight: FontWeight.w600,
                                    fontFamily: 'monospace',
                                  ),
                                ),
                              ),
                            ],
                          ),
                        );
                      },
                    ),
                    const SizedBox(height: 12),
                    Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      alignment: WrapAlignment.spaceBetween,
                      children: [
                        FButton(
                          variant: FButtonVariant.ghost,
                          size: FButtonSizeVariant.xs,
                          mainAxisSize: MainAxisSize.min,
                          onPress: _copySeedPhrase,
                          prefix: const Icon(Icons.copy_rounded, size: 14),
                          child: const Text('Copy',
                              style: TextStyle(fontSize: 12)),
                        ),
                        FButton(
                          variant: FButtonVariant.ghost,
                          size: FButtonSizeVariant.xs,
                          mainAxisSize: MainAxisSize.min,
                          onPress: () => setState(() {
                            _generateFreshSeedAndQuiz();
                            _seedRevealed = true;
                          }),
                          prefix: const Icon(Icons.refresh_rounded, size: 14),
                          child: const Text('New Seed',
                              style: TextStyle(fontSize: 12)),
                        ),
                        FButton(
                          variant: FButtonVariant.ghost,
                          size: FButtonSizeVariant.xs,
                          mainAxisSize: MainAxisSize.min,
                          onPress: () =>
                              setState(() => _seedRevealed = false),
                          child: const Text('Hide',
                              style: TextStyle(
                                  color: Color(0xFFA1A1AA), fontSize: 12)),
                        ),
                      ],
                    ),
                  ],
                ),
        ),
        if (_seedRevealed && _verifyIndices.length == 2) ...[
          const SizedBox(height: 16),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: palette.raisedSurface,
              borderRadius: BorderRadius.circular(12),
              border: Border.all(
                color: _isQuizPassed
                    ? palette.primary.withValues(alpha: 0.6)
                    : _isQuizWrong
                        ? Colors.redAccent.withValues(alpha: 0.6)
                        : palette.border,
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Quick Verify: Tap Word #${_verifyIndices[0] + 1}, then Word #${_verifyIndices[1] + 1}',
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 8),
                Row(
                  children: [
                    _verifySlot(
                      palette: palette,
                      label: 'Word #${_verifyIndices[0] + 1}',
                      value: _selectedVerifyWords.isNotEmpty
                          ? _selectedVerifyWords[0]
                          : null,
                      onClear: _selectedVerifyWords.isNotEmpty
                          ? () => setState(() => _selectedVerifyWords.removeAt(0))
                          : null,
                    ),
                    const SizedBox(width: 8),
                    _verifySlot(
                      palette: palette,
                      label: 'Word #${_verifyIndices[1] + 1}',
                      value: _selectedVerifyWords.length > 1
                          ? _selectedVerifyWords[1]
                          : null,
                      onClear: _selectedVerifyWords.length > 1
                          ? () => setState(() => _selectedVerifyWords.removeAt(1))
                          : null,
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: _verifyOptions.map((word) {
                    final selected = _selectedVerifyWords.contains(word);
                    return FButton(
                      variant: selected
                          ? FButtonVariant.primary
                          : FButtonVariant.outline,
                      size: FButtonSizeVariant.xs,
                      mainAxisSize: MainAxisSize.min,
                      selected: selected,
                      onPress: () => _toggleVerifyWord(word),
                      child: Text(
                        word,
                        style: TextStyle(
                          color: selected ? palette.onPrimary : Colors.white,
                          fontSize: 12,
                          fontFamily: 'monospace',
                        ),
                      ),
                    );
                  }).toList(),
                ),
                if (_isQuizWrong) ...[
                  const SizedBox(height: 8),
                  const Text(
                    'Order does not match. Tap a slot above to retry.',
                    style: TextStyle(color: Colors.redAccent, fontSize: 11),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 12),
          FCheckbox(
            value: _backupAcknowledged,
            onChange: (v) => setState(() => _backupAcknowledged = v),
            label: const Text(
              'I saved my 12-word phrase offline and understand it cannot be recovered if lost.',
              style: TextStyle(color: Color(0xFFD4D4D8), fontSize: 12),
            ),
          ),
        ],
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 16),
        FButton(
          variant: FButtonVariant.primary,
          size: FButtonSizeVariant.lg,
          onPress: canSubmit ? () => _submitCreate(themeContext, palette) : null,
          prefix: _walletBusy
              ? const FCircularProgress(size: FCircularProgressSizeVariant.xs)
              : const Icon(Icons.verified_user_outlined, size: 17),
          child: _btnLabel(
            _walletBusy ? 'Securing Wallet...' : 'Create Secure Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildImportView(BuildContext themeContext, ThemePalette palette) {
    return Column(
      key: const ValueKey('step-import'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildStepHeader(
          palette: palette,
          title: 'Import Existing Wallet',
          subtitle: 'Restore your wallet with your 12-word BIP-39 phrase.',
          badge: 'BIP-39',
          onBack: () =>
              _goToStep(_hasExistingVault ? _AuthStep.unlock : _AuthStep.welcome),
        ),
        const SizedBox(height: 20),
        FTextField(
          key: const ValueKey('wallet-recovery-phrase'),
          control: FTextFieldControl.managed(controller: _seedCtrl),
          label: const Text('Recovery Phrase'),
          hint: 'Enter your 12-word BIP-39 recovery phrase',
          minLines: 3,
          maxLines: 3,
          prefixBuilder: (context, style, variants) =>
              FTextField.prefixIconBuilder(
            context,
            style,
            variants,
            const Icon(Icons.key_outlined, size: 17),
          ),
        ),
        const SizedBox(height: 12),
        _buildPasswordField(
          fieldKey: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          label: 'New Vault Password',
          hint: 'New Vault Password (min 8 characters)',
          obscure: _obscurePassword,
          onObscureChange: (v) => setState(() => _obscurePassword = v),
        ),
        const SizedBox(height: 12),
        _buildPasswordField(
          fieldKey: const ValueKey('wallet-password-confirm'),
          controller: _confirmPasswordCtrl,
          label: 'Confirm Password',
          hint: 'Confirm Vault Password',
          obscure: _obscureConfirm,
          onObscureChange: (v) => setState(() => _obscureConfirm = v),
          textInputAction: TextInputAction.done,
          onSubmit: (_) => _walletBusy ? null : _submitImport(themeContext, palette),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 20),
        FButton(
          variant: FButtonVariant.primary,
          size: FButtonSizeVariant.lg,
          onPress: _walletBusy ? null : () => _submitImport(themeContext, palette),
          prefix: _walletBusy
              ? const FCircularProgress(size: FCircularProgressSizeVariant.xs)
              : const Icon(Icons.download_rounded, size: 17),
          child: _btnLabel(
            _walletBusy ? 'Importing Wallet...' : 'Import Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _featurePill(ThemePalette palette, IconData icon, String label) {
    return FBadge(
      variant: FBadgeVariant.outline,
      style: FBadgeStyleDelta.delta(
        decoration: DecorationDelta.value(
          BoxDecoration(
            color: palette.raisedSurface,
            borderRadius: BorderRadius.circular(999),
            border: Border.all(color: palette.border),
          ),
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, color: palette.primary, size: 13),
          const SizedBox(width: 5),
          Text(
            label,
            style: const TextStyle(color: Color(0xFFD4D4D8), fontSize: 11),
          ),
        ],
      ),
    );
  }

  Widget _verifySlot({
    required ThemePalette palette,
    required String label,
    required String? value,
    required VoidCallback? onClear,
  }) {
    return Expanded(
      child: InkWell(
        onTap: onClear,
        borderRadius: BorderRadius.circular(8),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
          decoration: BoxDecoration(
            color: palette.background,
            borderRadius: BorderRadius.circular(8),
            border: Border.all(
              color: value != null ? palette.primary : palette.border,
            ),
          ),
          child: Text(
            value != null ? '$label: $value' : '$label: ____',
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: value != null ? Colors.white : const Color(0xFF71717A),
              fontSize: 12,
              fontFamily: 'monospace',
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildGoogleSignInButton(ThemePalette palette) {
    return _debugSocialButton(
      palette: palette,
      label: 'Continue with Google',
      provider: SocialAuthProvider.google,
      icon: const Icon(
        Icons.g_mobiledata_rounded,
        color: Color(0xFF60A5FA),
        size: 22,
      ),
      onTap: () => _signInWithProvider(SocialAuthProvider.google),
    );
  }

  Widget _debugSocialButton({
    required ThemePalette palette,
    required String label,
    required SocialAuthProvider provider,
    required Widget icon,
    required VoidCallback onTap,
  }) {
    final isPending = _socialBusy && _pendingProvider == provider;
    return FButton(
      variant: FButtonVariant.outline,
      size: FButtonSizeVariant.md,
      onPress: _socialBusy ? null : onTap,
      prefix: icon,
      suffix: isPending
          ? const FCircularProgress(size: FCircularProgressSizeVariant.xs)
          : null,
      child: _btnLabel(
        label,
        style: const TextStyle(fontSize: 13),
      ),
    );
  }

  Widget _buildErrorBanner(String message) {
    return Padding(
      padding: const EdgeInsets.only(top: 12),
      child: FAlert(
        variant: FAlertVariant.destructive,
        icon: const Icon(FLucideIcons.circleAlert, size: 16),
        title: Text(message),
      ),
    );
  }
}

class _AuthInputDialog extends StatefulWidget {
  const _AuthInputDialog({
    required this.palette,
    required this.animation,
    required this.title,
    required this.fieldKey,
    required this.hint,
    required this.icon,
    required this.keyboardType,
    required this.buttonLabel,
    this.description,
    this.note,
    this.maxLength,
  });

  final ThemePalette palette;
  final Animation<double> animation;
  final String title;
  final Key fieldKey;
  final String hint;
  final IconData icon;
  final TextInputType keyboardType;
  final String buttonLabel;
  final String? description;
  final String? note;
  final int? maxLength;

  @override
  State<_AuthInputDialog> createState() => _AuthInputDialogState();
}

class _AuthInputDialogState extends State<_AuthInputDialog> {
  final _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _submit() {
    final text = _controller.text.trim();
    if (text.isNotEmpty) {
      Navigator.pop(context, text);
    }
  }

  @override
  Widget build(BuildContext context) {
    return FDialog(
      animation: widget.animation,
      constraints: const BoxConstraints(minWidth: 280, maxWidth: 400),
      builder: (context, style) => Padding(
        padding: const EdgeInsets.all(22),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              widget.title,
              style: style.titleTextStyle.copyWith(fontSize: 17),
            ),
            const SizedBox(height: 10),
            if (widget.description != null) ...[
              Text(
                widget.description!,
                style: style.bodyTextStyle.copyWith(fontSize: 12.5),
              ),
              const SizedBox(height: 8),
            ],
            if (widget.note != null) ...[
              FBadge(
                variant: FBadgeVariant.outline,
                child: Text(
                  widget.note!,
                  style: TextStyle(color: widget.palette.primary, fontSize: 11.5),
                ),
              ),
              const SizedBox(height: 12),
            ],
            FTextField(
              key: widget.fieldKey,
              control: FTextFieldControl.managed(controller: _controller),
              autofocus: true,
              keyboardType: widget.keyboardType,
              maxLength: widget.maxLength,
              hint: widget.hint,
              onSubmit: (_) => _submit(),
              prefixBuilder: (context, fieldStyle, variants) =>
                  FTextField.prefixIconBuilder(
                context,
                fieldStyle,
                variants,
                Icon(widget.icon, size: 17),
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
                  onPress: () => Navigator.pop(context),
                  child: const Text('Cancel'),
                ),
                FButton(
                  variant: FButtonVariant.primary,
                  size: FButtonSizeVariant.sm,
                  mainAxisSize: MainAxisSize.min,
                  onPress: _submit,
                  child: Text(widget.buttonLabel),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}