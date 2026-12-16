import 'package:flutter/material.dart';

import '../services/equinox_intent_service.dart';
import '../services/theme_controller.dart';

/// Futuristic top-of-Dashboard AI Intent & `equinox://` Command Bar.
class AiIntentCommandBar extends StatefulWidget {
  const AiIntentCommandBar({
    super.key,
    required this.palette,
    required this.onExecuteIntent,
    this.compact = false,
  });

  final ThemePalette palette;
  final ValueChanged<EquinoxParsedIntent> onExecuteIntent;
  final bool compact;

  @override
  State<AiIntentCommandBar> createState() => _AiIntentCommandBarState();
}

class _AiIntentCommandBarState extends State<AiIntentCommandBar> {
  final TextEditingController _ctrl = TextEditingController();
  EquinoxParsedIntent? _livePreview;
  String? _errorText;

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _onChanged(String value) {
    final parsed = EquinoxIntentParser.tryParseCommand(value);
    setState(() {
      _livePreview = parsed;
      _errorText = null;
    });
  }

  void _submit([String? overrideText]) {
    final raw = (overrideText ?? _ctrl.text).trim();
    if (raw.isEmpty) {
      setState(() {
        _errorText =
            'Enter a command like "swap 10 tUSDT to tEQX" or "send 5 tEQX to <address>".';
      });
      return;
    }
    try {
      final parsed = EquinoxIntentParser.parseCommand(raw);
      setState(() {
        _livePreview = parsed;
        _errorText = null;
      });
      widget.onExecuteIntent(parsed);
    } on FormatException catch (e) {
      setState(() => _errorText = e.message);
    }
  }

  String _previewSummary(EquinoxParsedIntent intent) {
    final sourceTag =
        intent.source == EquinoxIntentSource.deepLink ? 'Deep Link' : 'AI Intent';
    if (intent.kind == EquinoxIntentKind.swap) {
      final from = intent.fromToken ?? 'Token';
      final to = intent.toToken ?? 'Token';
      final amt = intent.amountText.isEmpty ? '' : '${intent.amountText} ';
      return '$sourceTag • Swap $amt$from → $to';
    }
    final asset = intent.asset ?? 'EQX';
    final amt = intent.amountText.isEmpty ? '' : '${intent.amountText} ';
    final to = intent.recipient ?? '';
    return '$sourceTag • Send $amt$asset → $to';
  }

  @override
  Widget build(BuildContext context) {
    final palette = widget.palette;
    final preview = _livePreview;

    return Container(
      key: const ValueKey('ai-intent-command-bar'),
      padding: EdgeInsets.all(widget.compact ? 10 : 12),
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            palette.primary.withValues(alpha: 0.10),
            palette.surface,
            palette.accent.withValues(alpha: 0.07),
          ],
        ),
        borderRadius: BorderRadius.circular(16),
        border: Border.all(
          color: preview != null
              ? palette.primary.withValues(alpha: 0.6)
              : palette.border,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
                decoration: BoxDecoration(
                  color: palette.primary.withValues(alpha: 0.16),
                  borderRadius: BorderRadius.circular(9),
                  border: Border.all(
                    color: palette.primary.withValues(alpha: 0.42),
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      Icons.auto_awesome_rounded,
                      size: 13.5,
                      color: palette.primary,
                    ),
                    const SizedBox(width: 5),
                    Text(
                      'AI Intent',
                      style: TextStyle(
                        color: palette.primary,
                        fontSize: 11,
                        fontWeight: FontWeight.w800,
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: TextField(
                  key: const ValueKey('ai-intent-command-input'),
                  controller: _ctrl,
                  onChanged: _onChanged,
                  onSubmitted: (_) => _submit(),
                  textInputAction: TextInputAction.go,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w500,
                  ),
                  decoration: InputDecoration(
                    isDense: true,
                    filled: true,
                    fillColor: palette.inputWell,
                    hintText:
                        'swap 10 tUSDT to tEQX  •  send 5 tEQX to <address>  •  equinox://...',
                    hintStyle: const TextStyle(
                      color: Color(0xFF71717A),
                      fontSize: 11.5,
                    ),
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 11,
                      vertical: 9,
                    ),
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(10),
                      borderSide: BorderSide(color: palette.border),
                    ),
                    enabledBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(10),
                      borderSide: BorderSide(color: palette.border),
                    ),
                    focusedBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(10),
                      borderSide: BorderSide(color: palette.primary),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              FilledButton(
                key: const ValueKey('ai-intent-submit-btn'),
                onPressed: _submit,
                style: FilledButton.styleFrom(
                  backgroundColor: palette.primary,
                  foregroundColor: palette.onPrimary,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 13,
                    vertical: 10,
                  ),
                  minimumSize: const Size(0, 36),
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(10),
                  ),
                ),
                child: const Text(
                  'Go',
                  style: TextStyle(fontSize: 12, fontWeight: FontWeight.w800),
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              _QuickCommandChip(
                palette: palette,
                label: 'swap 10 tUSDT to tEQX',
                onTap: () {
                  _ctrl.text = 'swap 10 tUSDT to tEQX';
                  _onChanged(_ctrl.text);
                },
              ),
              _QuickCommandChip(
                palette: palette,
                label: 'send 5 tEQX to @builder.eqx',
                onTap: () {
                  _ctrl.text = 'send 5 tEQX to @builder.eqx';
                  _onChanged(_ctrl.text);
                },
              ),
              _QuickCommandChip(
                palette: palette,
                label: 'equinox://swap?from=tUSDT&to=tEQX&amount=10',
                onTap: () {
                  _ctrl.text = 'equinox://swap?from=tUSDT&to=tEQX&amount=10';
                  _onChanged(_ctrl.text);
                },
              ),
            ],
          ),
          if (preview != null) ...[
            const SizedBox(height: 8),
            Container(
              key: const ValueKey('ai-intent-preview-badge'),
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
              decoration: BoxDecoration(
                color: const Color(0xFF10B981).withValues(alpha: 0.12),
                borderRadius: BorderRadius.circular(9),
                border: Border.all(
                  color: const Color(0xFF10B981).withValues(alpha: 0.4),
                ),
              ),
              child: Row(
                children: [
                  const Icon(
                    Icons.bolt_rounded,
                    size: 14,
                    color: Color(0xFF10B981),
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      _previewSummary(preview),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Color(0xFFA7F3D0),
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
          if (_errorText != null) ...[
            const SizedBox(height: 8),
            Text(
              _errorText!,
              style: const TextStyle(
                color: Color(0xFFFCA5A5),
                fontSize: 11,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _QuickCommandChip extends StatelessWidget {
  const _QuickCommandChip({
    required this.palette,
    required this.label,
    required this.onTap,
  });

  final ThemePalette palette;
  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(999),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        decoration: BoxDecoration(
          color: palette.inputWell,
          borderRadius: BorderRadius.circular(999),
          border: Border.all(color: palette.border),
        ),
        child: Text(
          label,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(
            color: Colors.white70,
            fontSize: 10,
            fontFamily: 'monospace',
          ),
        ),
      ),
    );
  }
}
