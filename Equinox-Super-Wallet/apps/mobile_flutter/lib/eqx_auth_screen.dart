import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'eqx_multichain_vault.dart';
import 'services/social_auth_service.dart';

class EqxAuthScreen extends StatefulWidget {
  final void Function(String vaultName, String address) onAuthenticated;

  const EqxAuthScreen({super.key, required this.onAuthenticated});

  @override
  State<EqxAuthScreen> createState() => _EqxAuthScreenState();
}

class _EqxAuthScreenState extends State<EqxAuthScreen> {
  bool _isCreateMode = false;
  bool _isUnlockMode = true;
  bool _socialBusy = false;
  bool _walletBusy = false;
  SocialAuthProvider? _pendingProvider;
  final TextEditingController _nameCtrl =
      TextEditingController(text: 'Main Sovereign Vault');
  final TextEditingController _passwordCtrl = TextEditingController();
  final TextEditingController _confirmPasswordCtrl = TextEditingController();
  final TextEditingController _seedCtrl = TextEditingController();
  static const _socialAuthService = SocialAuthService();
  String _generatedSeed = '';
  String? _error;

  @override
  void initState() {
    super.initState();
    _generatedSeed = EqxMultiChainVault.generateNewMnemonic();
  }

  void _regenerateSeed() {
    setState(() => _generatedSeed = EqxMultiChainVault.generateNewMnemonic());
  }

  Future<void> _submit() async {
    final isImportMode = !_isCreateMode && !_isUnlockMode;
    final phrase = EqxMultiChainVault.normalizeMnemonic(_seedCtrl.text);
    if (isImportMode && !EqxMultiChainVault.isValidMnemonic(phrase)) {
      setState(() => _error = 'Invalid 12-word BIP-39 recovery phrase');
      return;
    }
    final password = _passwordCtrl.text;
    if (password.length < 8) {
      setState(() => _error = 'Password must be at least 8 characters');
      return;
    }
    if (!_isUnlockMode && password != _confirmPasswordCtrl.text) {
      setState(() => _error = 'Passwords do not match');
      return;
    }

    setState(() {
      _walletBusy = true;
      _error = null;
    });
    try {
      if (isImportMode) {
        final hasExistingVault = await EqxMultiChainVault.hasEncryptedVault();
        if (!mounted) return;
        if (hasExistingVault) {
          final replace = await showDialog<bool>(
            context: context,
            builder: (context) => AlertDialog(
              title: const Text('Replace wallet on this device?'),
              content: const Text(
                'Importing this recovery phrase will replace the encrypted '
                'wallet currently stored on this device.',
              ),
              actions: [
                TextButton(
                  onPressed: () => Navigator.pop(context, false),
                  child: const Text('Cancel'),
                ),
                FilledButton(
                  onPressed: () => Navigator.pop(context, true),
                  child: const Text('Replace wallet'),
                ),
              ],
            ),
          );
          if (replace != true || !mounted) return;
        }
      }
      final mnemonic = _isCreateMode
          ? _generatedSeed
          : isImportMode
              ? phrase
              : await EqxMultiChainVault.unlockVault(password);
      if (_isCreateMode || isImportMode) {
        await EqxMultiChainVault.createVault(
          mnemonic: mnemonic,
          password: password,
          replaceExisting: isImportMode,
        );
      }
      final addresses = await EqxMultiChainVault.deriveAddresses(mnemonic);
      if (!mounted) return;
      HapticFeedback.mediumImpact();
      final vaultName = _isCreateMode
          ? (_nameCtrl.text.trim().isEmpty
              ? 'Sovereign Vault'
              : _nameCtrl.text.trim())
          : 'Main Sovereign Vault';
      widget.onAuthenticated(vaultName, addresses.eqxAddress);
    } on WalletUnlockException {
      if (mounted) setState(() => _error = 'Incorrect password');
    } on Object catch (error) {
      if (mounted) setState(() => _error = 'Wallet operation failed: $error');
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

  Future<void> _signInWithPhone() async {
    if (_socialBusy) return;
    setState(() {
      _socialBusy = true;
      _pendingProvider = SocialAuthProvider.phone;
      _error = null;
    });
    try {
      final phoneNumber = await _showPhoneNumberDialog();
      if (phoneNumber == null || !mounted) return;
      await _socialAuthService.requestPhoneOtp(phoneNumber);
      if (!mounted) return;
      final otp = await _showOtpDialog(phoneNumber);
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

  Future<String?> _showPhoneNumberDialog() async {
    return showDialog<String>(
      context: context,
      builder: (context) => _AuthInputDialog(
        title: 'Continue with Phone',
        fieldKey: const ValueKey('social-phone-input'),
        hint: 'Phone number with country code',
        icon: Icons.phone,
        keyboardType: TextInputType.phone,
        buttonLabel: 'Send code',
        note: _socialAuthService.testMode
            ? 'Test mode: no SMS will be sent.'
            : null,
      ),
    );
  }

  Future<String?> _showOtpDialog(String phoneNumber) async {
    return showDialog<String>(
      context: context,
      builder: (context) => _AuthInputDialog(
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
  }

  @override
  void dispose() {
    _nameCtrl.dispose();
    _passwordCtrl.dispose();
    _confirmPasswordCtrl.dispose();
    _seedCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: const Color(0xFF070A10),
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 420),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Center(
                    child: Container(
                      width: 72,
                      height: 72,
                      decoration: BoxDecoration(
                        gradient: const LinearGradient(
                          colors: [Color(0xFF7C3AED), Color(0xFF10B981)],
                          begin: Alignment.topLeft,
                          end: Alignment.bottomRight,
                        ),
                        borderRadius: BorderRadius.circular(20),
                        boxShadow: [
                          BoxShadow(
                            color:
                                const Color(0xFF7C3AED).withValues(alpha: 0.28),
                            blurRadius: 24,
                            spreadRadius: 2,
                          ),
                        ],
                      ),
                      alignment: Alignment.center,
                      child: const Text(
                        'EQX',
                        style: TextStyle(
                          color: Color(0xFF070A10),
                          fontWeight: FontWeight.w900,
                          fontSize: 22,
                          letterSpacing: 1.2,
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(height: 18),
                  const Text(
                    'Equinox Super-Wallet',
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: Colors.white,
                      fontSize: 24,
                      fontWeight: FontWeight.bold,
                    ),
                  ),
                  const SizedBox(height: 6),
                  const Text(
                    'Non-Custodial Layer-1 Vault • Argon2id PoW',
                    textAlign: TextAlign.center,
                    style: TextStyle(color: Colors.white54, fontSize: 13),
                  ),
                  const SizedBox(height: 22),
                  Row(
                    children: [
                      const Expanded(
                        child: Text(
                          'QUICK SIGN-IN',
                          style: TextStyle(
                            color: Color(0xFF9CA3AF),
                            fontSize: 11,
                            fontWeight: FontWeight.w700,
                            letterSpacing: 1,
                          ),
                        ),
                      ),
                      if (_socialAuthService.testMode)
                        Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 8,
                            vertical: 4,
                          ),
                          decoration: BoxDecoration(
                            color:
                                const Color(0xFF7C3AED).withValues(alpha: 0.16),
                            borderRadius: BorderRadius.circular(20),
                            border: Border.all(
                              color: const Color(0xFF7C3AED)
                                  .withValues(alpha: 0.38),
                            ),
                          ),
                          child: const Text(
                            'TEST MODE',
                            style: TextStyle(
                              color: Color(0xFFC4B5FD),
                              fontSize: 9,
                              fontWeight: FontWeight.w800,
                              letterSpacing: 0.5,
                            ),
                          ),
                        ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  _socialButton(
                    label: 'Continue with Google',
                    icon: const Text(
                      'G',
                      style: TextStyle(
                        color: Color(0xFF60A5FA),
                        fontSize: 20,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                    provider: SocialAuthProvider.google,
                    onTap: () => _signInWithProvider(SocialAuthProvider.google),
                  ),
                  const SizedBox(height: 9),
                  _socialButton(
                    label: 'Continue with Phone (OTP)',
                    icon: const Icon(
                      Icons.sms_outlined,
                      color: Color(0xFF34D399),
                      size: 20,
                    ),
                    provider: SocialAuthProvider.phone,
                    onTap: _signInWithPhone,
                  ),
                  const SizedBox(height: 9),
                  _socialButton(
                    label: 'Continue with Apple',
                    icon: const Icon(
                      Icons.phone_iphone_rounded,
                      color: Colors.white,
                      size: 20,
                    ),
                    provider: SocialAuthProvider.apple,
                    onTap: () => _signInWithProvider(SocialAuthProvider.apple),
                  ),
                  if (_socialAuthService.testMode) ...[
                    const SizedBox(height: 8),
                    const Text(
                      'Social sign-in is simulated until Web3Auth / MPC is configured.',
                      textAlign: TextAlign.center,
                      style: TextStyle(color: Colors.white38, fontSize: 10),
                    ),
                  ],
                  const SizedBox(height: 18),
                  Row(
                    children: [
                      const Expanded(child: Divider(color: Colors.white12)),
                      Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 10),
                        child: Text(
                          'or use self-custody recovery',
                          style: TextStyle(
                            color: Colors.white.withValues(alpha: 0.58),
                            fontSize: 11,
                          ),
                        ),
                      ),
                      const Expanded(child: Divider(color: Colors.white12)),
                    ],
                  ),
                  const SizedBox(height: 24),
                  Container(
                    padding: const EdgeInsets.all(4),
                    decoration: BoxDecoration(
                      color: const Color(0xFF131A2A),
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(color: Colors.white10),
                    ),
                    child: Row(
                      children: [
                        _modeTab('Unlock Wallet', _isUnlockMode, () {
                          setState(() {
                            _isCreateMode = false;
                            _isUnlockMode = true;
                            _error = null;
                          });
                        }),
                        _modeTab('Import 12-Word Seed',
                            !_isCreateMode && !_isUnlockMode, () {
                          setState(() {
                            _isCreateMode = false;
                            _isUnlockMode = false;
                            _error = null;
                          });
                        }),
                        _modeTab('Create 12-Word Seed', _isCreateMode, () {
                          setState(() {
                            _isCreateMode = true;
                            _isUnlockMode = false;
                            _error = null;
                          });
                        }),
                      ],
                    ),
                  ),
                  const SizedBox(height: 20),
                  if (_isCreateMode) ...[
                    TextField(
                      controller: _nameCtrl,
                      style: const TextStyle(color: Colors.white),
                      decoration: _dec('Vault Name (e.g. Personal Vault)',
                          Icons.account_balance_wallet_outlined),
                    ),
                    const SizedBox(height: 12),
                    Container(
                      padding: const EdgeInsets.all(14),
                      decoration: BoxDecoration(
                        color: const Color(0xFF131A2A),
                        borderRadius: BorderRadius.circular(14),
                        border: Border.all(
                            color:
                                const Color(0xFF10B981).withValues(alpha: 0.4)),
                      ),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            mainAxisAlignment: MainAxisAlignment.spaceBetween,
                            children: [
                              const Text(
                                '12-Word Recovery Phrase',
                                style: TextStyle(
                                    color: Color(0xFF34D399),
                                    fontSize: 12,
                                    fontWeight: FontWeight.bold),
                              ),
                              InkWell(
                                onTap: _regenerateSeed,
                                child: const Icon(Icons.refresh,
                                    color: Colors.white70, size: 18),
                              ),
                            ],
                          ),
                          const SizedBox(height: 8),
                          SelectableText(
                            _generatedSeed,
                            style: const TextStyle(
                                color: Colors.white, fontSize: 13, height: 1.5),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 12),
                  ] else if (!_isUnlockMode) ...[
                    TextField(
                      key: const ValueKey('wallet-recovery-phrase'),
                      controller: _seedCtrl,
                      maxLines: 2,
                      style: const TextStyle(color: Colors.white, fontSize: 13),
                      decoration: _dec(
                          'Enter your 12-word BIP-39 recovery phrase',
                          Icons.key_outlined),
                    ),
                    const SizedBox(height: 12),
                  ],
                  TextField(
                    key: const ValueKey('wallet-password'),
                    controller: _passwordCtrl,
                    obscureText: true,
                    style: const TextStyle(color: Colors.white),
                    decoration: _dec('Vault Password (min 8 characters)',
                        Icons.lock_outline),
                  ),
                  if (!_isUnlockMode) ...[
                    const SizedBox(height: 12),
                    TextField(
                      key: const ValueKey('wallet-password-confirm'),
                      controller: _confirmPasswordCtrl,
                      obscureText: true,
                      style: const TextStyle(color: Colors.white),
                      decoration: _dec(
                        'Confirm Vault Password',
                        Icons.lock_outline,
                      ),
                    ),
                  ],
                  if (_error != null) ...[
                    const SizedBox(height: 10),
                    Text(_error!,
                        style: const TextStyle(
                            color: Colors.redAccent, fontSize: 12)),
                  ],
                  const SizedBox(height: 20),
                  ElevatedButton(
                    onPressed: _socialBusy || _walletBusy ? null : _submit,
                    style: ElevatedButton.styleFrom(
                      backgroundColor: const Color(0xFF10B981),
                      foregroundColor: const Color(0xFF070A10),
                      padding: const EdgeInsets.symmetric(vertical: 15),
                      shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(14)),
                    ),
                    child: Text(
                      _walletBusy
                          ? 'Securing Wallet...'
                          : _isCreateMode
                              ? 'Create Secure Wallet'
                              : _isUnlockMode
                                  ? 'Unlock & Login'
                                  : 'Import Wallet',
                      style: const TextStyle(
                          fontSize: 15, fontWeight: FontWeight.bold),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _socialButton({
    required String label,
    required Widget icon,
    required SocialAuthProvider provider,
    required VoidCallback onTap,
  }) {
    final isPending = _socialBusy && _pendingProvider == provider;
    final accent = switch (provider) {
      SocialAuthProvider.google => const Color(0xFF60A5FA),
      SocialAuthProvider.phone => const Color(0xFF10B981),
      SocialAuthProvider.apple => const Color(0xFFC4B5FD),
    };
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(14),
      child: InkWell(
        onTap: _socialBusy ? null : onTap,
        borderRadius: BorderRadius.circular(14),
        child: Ink(
          height: 50,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: const Color(0xFF131A2A),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: accent.withValues(alpha: 0.28)),
          ),
          child: Row(
            children: [
              SizedBox(
                width: 26,
                child: Center(child: icon),
              ),
              Expanded(
                child: Text(
                  label,
                  textAlign: TextAlign.center,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              SizedBox(
                width: 20,
                child: isPending
                    ? const SizedBox(
                        width: 15,
                        height: 15,
                        child: CircularProgressIndicator(
                          color: Color(0xFF34D399),
                          strokeWidth: 2,
                        ),
                      )
                    : const Icon(
                        Icons.arrow_forward_ios_rounded,
                        color: Colors.white38,
                        size: 12,
                      ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _modeTab(String label, bool active, VoidCallback onTap) {
    return Expanded(
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 11),
          decoration: BoxDecoration(
            color: active ? const Color(0xFF10B981) : Colors.transparent,
            borderRadius: BorderRadius.circular(10),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            style: TextStyle(
              color: active ? const Color(0xFF070A10) : Colors.white60,
              fontWeight: FontWeight.bold,
              fontSize: 11,
            ),
          ),
        ),
      ),
    );
  }

  InputDecoration _dec(String hint, IconData icon) {
    return InputDecoration(
      prefixIcon: Icon(icon, color: Colors.white54, size: 19),
      hintText: hint,
      hintStyle: const TextStyle(color: Colors.white38, fontSize: 12),
      filled: true,
      fillColor: const Color(0xFF131A2A),
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(14),
        borderSide: const BorderSide(color: Colors.white10),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(14),
        borderSide: const BorderSide(color: Colors.white10),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(14),
        borderSide: const BorderSide(color: Color(0xFF10B981)),
      ),
    );
  }
}

class _AuthInputDialog extends StatefulWidget {
  const _AuthInputDialog({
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
      backgroundColor: const Color(0xFF131A2A),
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
              style: const TextStyle(color: Color(0xFF34D399), fontSize: 12),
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
              hintStyle: const TextStyle(color: Colors.white38, fontSize: 12),
              filled: true,
              fillColor: const Color(0xFF0B0F19),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(14),
                borderSide: const BorderSide(color: Colors.white10),
              ),
              enabledBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(14),
                borderSide: const BorderSide(color: Colors.white10),
              ),
              focusedBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(14),
                borderSide: const BorderSide(color: Color(0xFF10B981)),
              ),
            ),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        ElevatedButton(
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
