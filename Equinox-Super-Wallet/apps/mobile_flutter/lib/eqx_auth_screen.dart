import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'eqx_multichain_vault.dart';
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

  const EqxAuthScreen({super.key, required this.onAuthenticated});

  @override
  State<EqxAuthScreen> createState() => _EqxAuthScreenState();
}

class _EqxAuthScreenState extends State<EqxAuthScreen> {
  static const _socialAuthService = SocialAuthService();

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
    } catch (_) {
      // Safe fallback when secure storage plugin is unavailable in unit tests.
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

  Future<bool?> _confirmReplaceVault(ThemePalette palette) {
    return showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: palette.surface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(14),
          side: BorderSide(color: palette.border),
        ),
        title: const Text('Replace wallet on this device?'),
        content: const Text(
          'This will replace the encrypted wallet currently stored on this device. '
          'Make sure you have backed up your previous recovery phrase first.',
          style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 13),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Replace Wallet'),
          ),
        ],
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

  Future<void> _submitCreate(ThemePalette palette) async {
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
      if (!mounted) return;
      if (hasExisting) {
        final replace = await _confirmReplaceVault(palette);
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

  Future<void> _submitImport(ThemePalette palette) async {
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
      if (!mounted) return;
      if (hasExisting) {
        final replace = await _confirmReplaceVault(palette);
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
      widget.onAuthenticated(result.vaultName, '');
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Social sign-in failed: $error');
    } finally {
      if (mounted) {
        setState(() {
          _socialBusy = false;
          _pendingProvider = null;
        });
      }
    }
  }

  Future<void> _signInWithPhone(ThemePalette palette) async {
    if (_socialBusy) return;
    setState(() {
      _socialBusy = true;
      _pendingProvider = SocialAuthProvider.phone;
      _error = null;
    });
    try {
      final phoneNumber = await showDialog<String>(
        context: context,
        builder: (context) => _AuthInputDialog(
          palette: palette,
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
      if (phoneNumber == null || !mounted) return;
      await _socialAuthService.requestPhoneOtp(phoneNumber);
      if (!mounted) return;
      final otp = await showDialog<String>(
        context: context,
        builder: (context) => _AuthInputDialog(
          palette: palette,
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
      widget.onAuthenticated(result.vaultName, '');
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
    return ValueListenableBuilder<PremiumSkin>(
      valueListenable: ThemeController.skin,
      builder: (context, skin, _) {
        final palette = ThemeController.paletteFor(skin);
        return Scaffold(
          backgroundColor: palette.background,
          body: SafeArea(
            child: Center(
              child: SingleChildScrollView(
                padding:
                    const EdgeInsets.symmetric(horizontal: 20, vertical: 28),
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 420),
                  child: Container(
                    padding: const EdgeInsets.all(24),
                    decoration: BoxDecoration(
                      color: palette.surface,
                      borderRadius: BorderRadius.circular(16),
                      border: Border.all(color: palette.border),
                    ),
                    child: AnimatedSwitcher(
                      duration: const Duration(milliseconds: 220),
                      child: switch (_step) {
                        _AuthStep.welcome => _buildWelcomeView(palette),
                        _AuthStep.unlock => _buildUnlockView(palette),
                        _AuthStep.createCredentials =>
                          _buildCreateCredentialsView(palette),
                        _AuthStep.createBackup =>
                          _buildCreateBackupView(palette),
                        _AuthStep.importWallet => _buildImportView(palette),
                      },
                    ),
                  ),
                ),
              ),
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
          width: 56,
          height: 56,
          decoration: BoxDecoration(
            color: palette.raisedSurface,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(
              color: palette.primary.withValues(alpha: 0.45),
              width: 1.2,
            ),
          ),
          alignment: Alignment.center,
          child: Text(
            'EQX',
            style: TextStyle(
              color: palette.primary,
              fontWeight: FontWeight.w800,
              fontSize: 18,
              letterSpacing: 1.2,
            ),
          ),
        ),
        const SizedBox(height: 16),
        const Text(
          'Equinox Super-Wallet',
          textAlign: TextAlign.center,
          style: TextStyle(
            color: Colors.white,
            fontSize: 22,
            fontWeight: FontWeight.w700,
            letterSpacing: -0.3,
          ),
        ),
        const SizedBox(height: 6),
        Text(
          subtitle ?? 'Non-Custodial Layer-1 Vault • Argon2id PoW',
          textAlign: TextAlign.center,
          style: const TextStyle(color: Color(0xFFA1A1AA), fontSize: 13),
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
            InkWell(
              onTap: onBack,
              borderRadius: BorderRadius.circular(8),
              child: Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: palette.raisedSurface,
                  borderRadius: BorderRadius.circular(8),
                  border: Border.all(color: palette.border),
                ),
                child: const Icon(
                  Icons.arrow_back_rounded,
                  color: Colors.white70,
                  size: 18,
                ),
              ),
            ),
            const Spacer(),
            if (badge != null)
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.12),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: palette.primary.withValues(alpha: 0.35),
                  ),
                ),
                child: Text(
                  badge,
                  style: TextStyle(
                    color: palette.primary,
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                  ),
                ),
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

  Widget _buildWelcomeView(ThemePalette palette) {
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
        const SizedBox(height: 28),
        FilledButton.icon(
          onPressed: () => _goToStep(_AuthStep.createCredentials),
          icon: const Icon(Icons.add_circle_outline_rounded, size: 18),
          label: const Text(
            'Create New Wallet',
            style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
        const SizedBox(height: 10),
        OutlinedButton.icon(
          onPressed: () => _goToStep(_AuthStep.importWallet),
          icon: const Icon(Icons.key_outlined, size: 18),
          label: const Text(
            'Import Existing Wallet',
            style: TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
          ),
        ),
        if (_hasExistingVault) ...[
          const SizedBox(height: 12),
          TextButton(
            onPressed: () => _goToStep(_AuthStep.unlock),
            child: Text(
              'Unlock existing vault on this device',
              style: TextStyle(color: palette.primary, fontSize: 13),
            ),
          ),
        ],
        if (_socialAuthService.testMode) ...[
          const SizedBox(height: 20),
          Row(
            children: [
              Expanded(child: Divider(color: palette.border)),
              const Padding(
                padding: EdgeInsets.symmetric(horizontal: 10),
                child: Text(
                  'TEST MODE QUICK SIGN-IN',
                  style: TextStyle(
                    color: Color(0xFF71717A),
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.8,
                  ),
                ),
              ),
              Expanded(child: Divider(color: palette.border)),
            ],
          ),
          const SizedBox(height: 12),
          _debugSocialButton(
            palette: palette,
            label: 'Continue with Google',
            provider: SocialAuthProvider.google,
            icon: const Icon(Icons.g_mobiledata_rounded,
                color: Color(0xFF60A5FA), size: 22),
            onTap: () => _signInWithProvider(SocialAuthProvider.google),
          ),
          const SizedBox(height: 8),
          _debugSocialButton(
            palette: palette,
            label: 'Continue with Phone (OTP)',
            provider: SocialAuthProvider.phone,
            icon: const Icon(Icons.sms_outlined,
                color: Color(0xFF34D399), size: 18),
            onTap: () => _signInWithPhone(palette),
          ),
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
        const SizedBox(height: 24),
        TextField(
          key: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          obscureText: _obscurePassword,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          onSubmitted: (_) => _walletBusy ? null : _submitUnlock(),
          decoration: InputDecoration(
            prefixIcon:
                const Icon(Icons.lock_outline, color: Colors.white54, size: 19),
            hintText: 'Vault Password (min 8 characters)',
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscurePassword = !_obscurePassword),
              icon: Icon(
                _obscurePassword
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                color: Colors.white54,
                size: 19,
              ),
            ),
          ),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 18),
        FilledButton(
          onPressed: _walletBusy ? null : _submitUnlock,
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              if (_walletBusy) ...[
                SizedBox(
                  width: 15,
                  height: 15,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: palette.onPrimary,
                  ),
                ),
                const SizedBox(width: 9),
              ],
              Text(
                _walletBusy ? 'Unlocking Vault...' : 'Unlock Wallet',
                style:
                    const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
              ),
            ],
          ),
        ),
        const SizedBox(height: 18),
        Divider(color: palette.border),
        const SizedBox(height: 8),
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          spacing: 8,
          runSpacing: 4,
          children: [
            TextButton(
              onPressed: () => _goToStep(_AuthStep.createCredentials),
              child: const Text(
                'Create New Wallet',
                style: TextStyle(color: Color(0xFFA1A1AA), fontSize: 12),
              ),
            ),
            TextButton(
              onPressed: () => _goToStep(_AuthStep.importWallet),
              child: Text(
                'Import 12-Word Seed',
                style: TextStyle(color: palette.primary, fontSize: 12),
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
        TextField(
          controller: _nameCtrl,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          decoration: const InputDecoration(
            prefixIcon: Icon(
              Icons.account_balance_wallet_outlined,
              color: Colors.white54,
              size: 19,
            ),
            hintText: 'Vault Name (e.g. Personal Vault)',
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          key: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          obscureText: _obscurePassword,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          decoration: InputDecoration(
            prefixIcon:
                const Icon(Icons.lock_outline, color: Colors.white54, size: 19),
            hintText: 'Vault Password (min 8 characters)',
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscurePassword = !_obscurePassword),
              icon: Icon(
                _obscurePassword
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                color: Colors.white54,
                size: 19,
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          key: const ValueKey('wallet-password-confirm'),
          controller: _confirmPasswordCtrl,
          obscureText: _obscureConfirm,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          onSubmitted: (_) => _proceedToSeedStep(),
          decoration: InputDecoration(
            prefixIcon:
                const Icon(Icons.lock_outline, color: Colors.white54, size: 19),
            hintText: 'Confirm Vault Password',
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscureConfirm = !_obscureConfirm),
              icon: Icon(
                _obscureConfirm
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                color: Colors.white54,
                size: 19,
              ),
            ),
          ),
        ),
        const SizedBox(height: 14),
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: palette.raisedSurface,
            borderRadius: BorderRadius.circular(10),
            border: Border.all(color: palette.border),
          ),
          child: const Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(Icons.visibility_off_outlined,
                  color: Color(0xFFA1A1AA), size: 17),
              SizedBox(width: 10),
              Expanded(
                child: Text(
                  'Your 12-word recovery phrase will be generated on the next '
                  'step and kept hidden until you reveal it.',
                  style: TextStyle(
                    color: Color(0xFFA1A1AA),
                    fontSize: 12,
                    height: 1.4,
                  ),
                ),
              ),
            ],
          ),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 20),
        FilledButton.icon(
          onPressed: _proceedToSeedStep,
          icon: const Icon(Icons.arrow_forward_rounded, size: 18),
          label: const Text(
            'Continue & Generate Seed',
            style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildCreateBackupView(ThemePalette palette) {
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
                      OutlinedButton.icon(
                        onPressed: () => setState(() => _seedRevealed = true),
                        icon: const Icon(Icons.visibility_outlined, size: 16),
                        label: const Text('Tap to Reveal 12-Word Phrase'),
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
                      spacing: 4,
                      runSpacing: 4,
                      alignment: WrapAlignment.spaceBetween,
                      children: [
                        TextButton.icon(
                          onPressed: _copySeedPhrase,
                          icon: const Icon(Icons.copy_rounded, size: 15),
                          label: const Text('Copy',
                              style: TextStyle(fontSize: 12)),
                        ),
                        TextButton.icon(
                          onPressed: () => setState(() {
                            _generateFreshSeedAndQuiz();
                            _seedRevealed = true;
                          }),
                          icon: const Icon(Icons.refresh_rounded, size: 15),
                          label: const Text('New Seed',
                              style: TextStyle(fontSize: 12)),
                        ),
                        TextButton(
                          onPressed: () =>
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
                    return ChoiceChip(
                      label: Text(
                        word,
                        style: TextStyle(
                          color: selected ? palette.onPrimary : Colors.white,
                          fontSize: 12,
                          fontFamily: 'monospace',
                        ),
                      ),
                      selected: selected,
                      selectedColor: palette.primary,
                      backgroundColor: palette.background,
                      side: BorderSide(color: palette.border),
                      onSelected: (_) => _toggleVerifyWord(word),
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
          const SizedBox(height: 10),
          Material(
            type: MaterialType.transparency,
            child: CheckboxListTile(
              value: _backupAcknowledged,
              onChanged: (v) => setState(() => _backupAcknowledged = v ?? false),
              contentPadding: EdgeInsets.zero,
              controlAffinity: ListTileControlAffinity.leading,
              activeColor: palette.primary,
              title: const Text(
                'I saved my 12-word phrase offline and understand it cannot be recovered if lost.',
                style: TextStyle(color: Color(0xFFD4D4D8), fontSize: 12),
              ),
            ),
          ),
        ],
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 16),
        FilledButton(
          onPressed: canSubmit ? () => _submitCreate(palette) : null,
          child: Text(
            _walletBusy ? 'Securing Wallet...' : 'Create Secure Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildImportView(ThemePalette palette) {
    return Column(
      key: const ValueKey('step-import'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildStepHeader(
          palette: palette,
          title: 'Import Existing Wallet',
          subtitle: 'Restore your wallet with your 12-word BIP-39 phrase.',
          onBack: () =>
              _goToStep(_hasExistingVault ? _AuthStep.unlock : _AuthStep.welcome),
        ),
        const SizedBox(height: 20),
        TextField(
          key: const ValueKey('wallet-recovery-phrase'),
          controller: _seedCtrl,
          maxLines: 3,
          style: const TextStyle(
            color: Colors.white,
            fontSize: 13,
            fontFamily: 'monospace',
          ),
          decoration: const InputDecoration(
            prefixIcon:
                Icon(Icons.key_outlined, color: Colors.white54, size: 19),
            hintText: 'Enter your 12-word BIP-39 recovery phrase',
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          key: const ValueKey('wallet-password'),
          controller: _passwordCtrl,
          obscureText: _obscurePassword,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          decoration: InputDecoration(
            prefixIcon:
                const Icon(Icons.lock_outline, color: Colors.white54, size: 19),
            hintText: 'New Vault Password (min 8 characters)',
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscurePassword = !_obscurePassword),
              icon: Icon(
                _obscurePassword
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                color: Colors.white54,
                size: 19,
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          key: const ValueKey('wallet-password-confirm'),
          controller: _confirmPasswordCtrl,
          obscureText: _obscureConfirm,
          style: const TextStyle(color: Colors.white, fontSize: 14),
          onSubmitted: (_) => _walletBusy ? null : _submitImport(palette),
          decoration: InputDecoration(
            prefixIcon:
                const Icon(Icons.lock_outline, color: Colors.white54, size: 19),
            hintText: 'Confirm Vault Password',
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscureConfirm = !_obscureConfirm),
              icon: Icon(
                _obscureConfirm
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                color: Colors.white54,
                size: 19,
              ),
            ),
          ),
        ),
        if (_error != null) _buildErrorBanner(_error!),
        const SizedBox(height: 20),
        FilledButton(
          onPressed: _walletBusy ? null : () => _submitImport(palette),
          child: Text(
            _walletBusy ? 'Importing Wallet...' : 'Import Wallet',
            style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _featurePill(ThemePalette palette, IconData icon, String label) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
      decoration: BoxDecoration(
        color: palette.raisedSurface,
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

  Widget _debugSocialButton({
    required ThemePalette palette,
    required String label,
    required SocialAuthProvider provider,
    required Widget icon,
    required VoidCallback onTap,
  }) {
    final isPending = _socialBusy && _pendingProvider == provider;
    return OutlinedButton(
      onPressed: _socialBusy ? null : onTap,
      child: Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          icon,
          const SizedBox(width: 8),
          Flexible(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(fontSize: 13),
            ),
          ),
          if (isPending) ...[
            const SizedBox(width: 10),
            SizedBox(
              width: 14,
              height: 14,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: palette.primary,
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildErrorBanner(String message) {
    return Container(
      margin: const EdgeInsets.only(top: 12),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: BoxDecoration(
        color: Colors.redAccent.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: Colors.redAccent.withValues(alpha: 0.45)),
      ),
      child: Row(
        children: [
          const Icon(Icons.error_outline, color: Colors.redAccent, size: 16),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              message,
              style: const TextStyle(color: Colors.redAccent, fontSize: 12),
            ),
          ),
        ],
      ),
    );
  }
}

class _AuthInputDialog extends StatefulWidget {
  const _AuthInputDialog({
    required this.palette,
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

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      backgroundColor: widget.palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(color: widget.palette.border),
      ),
      title: Text(widget.title),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.description != null) ...[
            Text(
              widget.description!,
              style: const TextStyle(color: Colors.white70, fontSize: 12),
            ),
            const SizedBox(height: 10),
          ],
          if (widget.note != null) ...[
            Text(
              widget.note!,
              style: TextStyle(color: widget.palette.primary, fontSize: 12),
            ),
            const SizedBox(height: 12),
          ],
          TextField(
            key: widget.fieldKey,
            controller: _controller,
            autofocus: true,
            keyboardType: widget.keyboardType,
            maxLength: widget.maxLength,
            decoration: InputDecoration(
              prefixIcon: Icon(widget.icon, color: Colors.white54, size: 19),
              hintText: widget.hint,
            ),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () {
            if (_controller.text.trim().isNotEmpty) {
              Navigator.pop(context, _controller.text.trim());
            }
          },
          child: Text(widget.buttonLabel),
        ),
      ],
    );
  }
}