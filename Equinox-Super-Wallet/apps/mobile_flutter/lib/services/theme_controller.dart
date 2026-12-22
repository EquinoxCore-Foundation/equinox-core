import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:forui/forui.dart';

import '../theme/equinox_design_tokens.dart';

enum PremiumSkin {
  obsidianEmerald,
  royalGoldVip,
  pureOledStealth,
}

class ThemePalette {
  const ThemePalette({
    required this.background,
    required this.surface,
    required this.raisedSurface,
    required this.primary,
    required this.accent,
    required this.onPrimary,
    required this.border,
    this.primaryEnd = const Color(0xFF00C27E),
    this.cardGradientTop = const Color(0xFF121A26),
    this.cardGradientBottom = const Color(0xFF0B0F16),
    this.inputWell = const Color(0xFF070A10),
  });

  static const Color disabledSurface = Color(0xFF18202B);
  static const Color disabledBorder = Color(0xFF2A3647);
  static const Color disabledText = Color(0xFF94A3B8);

  final Color background;
  final Color surface;
  final Color raisedSurface;
  final Color primary;
  final Color primaryEnd;
  final Color accent;
  final Color onPrimary;
  final Color border;
  final Color cardGradientTop;
  final Color cardGradientBottom;
  final Color inputWell;
}

class ThemeController {
  ThemeController._();

  static const _storageKey = 'premium_theme_skin';
  static const _storage = FlutterSecureStorage();
  static final ValueNotifier<PremiumSkin> skin =
      ValueNotifier(PremiumSkin.obsidianEmerald);

  static PremiumSkin get currentSkin => skin.value;

  static ThemePalette paletteFor(PremiumSkin value) {
    switch (value) {
      case PremiumSkin.obsidianEmerald:
        return const ThemePalette(
          background: Color(0xFF06080D),
          surface: Color(0xFF0D121A),
          raisedSurface: Color(0xFF151E2C),
          primary: Color(0xFF00E599),
          primaryEnd: Color(0xFF00C27E),
          accent: Color(0xFF8B5CF6),
          onPrimary: Color(0xFF041A12),
          border: Color(0x14FFFFFF),
          cardGradientTop: Color(0xFF121A26),
          cardGradientBottom: Color(0xFF0B0F16),
          inputWell: Color(0xFF070A10),
        );
      case PremiumSkin.royalGoldVip:
        return const ThemePalette(
          background: Color(0xFF090806),
          surface: Color(0xFF13110C),
          raisedSurface: Color(0xFF1E1911),
          primary: Color(0xFFF0CA5A),
          primaryEnd: Color(0xFFD4AF37),
          accent: Color(0xFFF59E0B),
          onPrimary: Color(0xFF140F03),
          border: Color(0x2EE8C565),
          cardGradientTop: Color(0xFF1A160E),
          cardGradientBottom: Color(0xFF0E0C08),
          inputWell: Color(0xFF070604),
        );
      case PremiumSkin.pureOledStealth:
        return const ThemePalette(
          background: Color(0xFF000000),
          surface: Color(0xFF0A0D12),
          raisedSurface: Color(0xFF131924),
          primary: Color(0xFF22D3EE),
          primaryEnd: Color(0xFF06B6D4),
          accent: Color(0xFFE4E4E7),
          onPrimary: Color(0xFF021014),
          border: Color(0x16FFFFFF),
          cardGradientTop: Color(0xFF10151F),
          cardGradientBottom: Color(0xFF06080C),
          inputWell: Color(0xFF030508),
        );
    }
  }

  static String labelFor(PremiumSkin value) {
    switch (value) {
      case PremiumSkin.obsidianEmerald:
        return 'Obsidian Emerald';
      case PremiumSkin.royalGoldVip:
        return 'Royal Gold VIP';
      case PremiumSkin.pureOledStealth:
        return 'Pure OLED Stealth';
    }
  }

  /// Maps [PremiumSkin] to the three-layer [EquinoxSkin] token preset.
  static EquinoxSkin equinoxSkinFor(PremiumSkin value) {
    switch (value) {
      case PremiumSkin.obsidianEmerald:
        return EquinoxSkin.obsidian;
      case PremiumSkin.royalGoldVip:
        return EquinoxSkin.gold;
      case PremiumSkin.pureOledStealth:
        return EquinoxSkin.oled;
    }
  }

  /// Returns the [EquinoxDesignTokens] ThemeExtension matching [value].
  static EquinoxDesignTokens designTokensFor(PremiumSkin value) =>
      EquinoxDesignTokens.fromSkin(equinoxSkinFor(value));

  static Future<void> initialize() async {
    try {
      final savedName = await _storage.read(key: _storageKey);
      if (savedName == null) return;
      for (final value in PremiumSkin.values) {
        if (value.name == savedName) {
          skin.value = value;
          return;
        }
      }
    } catch (error, stackTrace) {
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stackTrace,
          library: 'theme controller',
          context: ErrorDescription('while loading the saved theme'),
        ),
      );
    }
  }

  static Future<void> setSkin(PremiumSkin value) async {
    skin.value = value;
    await _storage.write(key: _storageKey, value: value.name);
  }
}

/// Shared elevated glass card decoration for institutional exchange depth.
BoxDecoration eqxElevatedCardDecoration(
  ThemePalette palette, {
  double radius = 18,
  Color? borderColor,
  bool hovered = false,
  bool active = false,
}) {
  final effectiveBorder = active
      ? palette.primary.withValues(alpha: 0.65)
      : hovered
          ? Colors.white.withValues(alpha: 0.16)
          : borderColor ?? palette.border;
  return BoxDecoration(
    gradient: LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: [
        hovered ? palette.raisedSurface : palette.cardGradientTop,
        palette.cardGradientBottom,
      ],
    ),
    borderRadius: BorderRadius.circular(radius),
    border: Border.all(color: effectiveBorder, width: active ? 1.25 : 1),
    boxShadow: [
      BoxShadow(
        color: Colors.black.withValues(alpha: 0.42),
        blurRadius: 20,
        offset: const Offset(0, 8),
      ),
      if (active)
        BoxShadow(
          color: palette.primary.withValues(alpha: 0.14),
          blurRadius: 18,
        ),
    ],
  );
}

/// Shared primary gradient CTA decoration with subtle outer glow and crisp disabled slate.
BoxDecoration eqxPrimaryGradientDecoration(
  ThemePalette palette, {
  BorderRadiusGeometry borderRadius = const BorderRadius.all(Radius.circular(12)),
  bool hovered = false,
  bool disabled = false,
}) {
  if (disabled) {
    return BoxDecoration(
      color: ThemePalette.disabledSurface,
      borderRadius: borderRadius,
      border: Border.all(color: ThemePalette.disabledBorder),
    );
  }
  return BoxDecoration(
    gradient: LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: [
        hovered ? Color.lerp(palette.primary, Colors.white, 0.10)! : palette.primary,
        palette.primaryEnd,
      ],
    ),
    borderRadius: borderRadius,
    boxShadow: [
      BoxShadow(
        color: palette.primary.withValues(alpha: hovered ? 0.36 : 0.24),
        blurRadius: hovered ? 20 : 14,
        offset: const Offset(0, 4),
      ),
    ],
  );
}

/// Reusable desktop hover wrapper providing subtle surface lift and rim highlight.
class EqxHoverSurface extends StatefulWidget {
  const EqxHoverSurface({
    super.key,
    required this.builder,
    this.onTap,
    this.borderRadius = const BorderRadius.all(Radius.circular(16)),
  });

  final Widget Function(BuildContext context, bool hovered) builder;
  final VoidCallback? onTap;
  final BorderRadius borderRadius;

  @override
  State<EqxHoverSurface> createState() => _EqxHoverSurfaceState();
}

class _EqxHoverSurfaceState extends State<EqxHoverSurface> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final content = AnimatedContainer(
      duration: const Duration(milliseconds: 160),
      curve: Curves.easeOutCubic,
      transform: Matrix4.translationValues(0, _hovered ? -1.5 : 0, 0),
      child: widget.builder(context, _hovered),
    );
    return MouseRegion(
      cursor: widget.onTap != null
          ? SystemMouseCursors.click
          : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: widget.onTap != null
          ? Material(
              color: Colors.transparent,
              borderRadius: widget.borderRadius,
              child: InkWell(
                onTap: widget.onTap,
                borderRadius: widget.borderRadius,
                child: content,
              ),
            )
          : content,
    );
  }
}

/// Builds a [FThemeData] aligned with [palette] for the Pro Crypto Exchange UI.
FThemeData buildEqxForuiTheme(ThemePalette palette, {bool touch = false}) {
  final colors = FColors(
    brightness: Brightness.dark,
    systemOverlayStyle: SystemUiOverlayStyle.light,
    barrier: const Color(0x99000000),
    background: palette.background,
    foreground: const Color(0xFFFAFAFA),
    primary: palette.primary,
    primaryForeground: palette.onPrimary,
    secondary: palette.raisedSurface,
    secondaryForeground: const Color(0xFFE4E4E7),
    muted: palette.raisedSurface,
    mutedForeground: const Color(0xFFA1A1AA),
    destructive: const Color(0xFFF43F5E),
    destructiveForeground: const Color(0xFFFAFAFA),
    error: const Color(0xFFF43F5E),
    errorForeground: const Color(0xFFFAFAFA),
    card: palette.surface,
    border: palette.border,
  );
  final typography = FTypography.inherit(colors: colors, touch: touch);
  final style = FStyle.inherit(
    colors: colors,
    typography: typography,
    touch: touch,
  );
  final baseButtonStyles = FButtonStyles.inherit(
    colors: colors,
    typography: typography,
    style: style,
    touch: touch,
  );
  final primarySizes = FButtonSizeStyles.inherit(
    typography: typography,
    style: style,
    touch: touch,
    decoration: (radius) => FVariants(
      eqxPrimaryGradientDecoration(palette, borderRadius: radius),
      variants: {
        [FTappableVariant.hovered, FTappableVariant.pressed]:
            eqxPrimaryGradientDecoration(
          palette,
          borderRadius: radius,
          hovered: true,
        ),
        [FTappableVariant.disabled]: eqxPrimaryGradientDecoration(
          palette,
          borderRadius: radius,
          disabled: true,
        ),
        [FTappableVariant.selected]: eqxPrimaryGradientDecoration(
          palette,
          borderRadius: radius,
          hovered: true,
        ),
        [FTappableVariant.selected.and(FTappableVariant.disabled)]:
            eqxPrimaryGradientDecoration(
          palette,
          borderRadius: radius,
          disabled: true,
        ),
      },
    ),
    foregroundColor: palette.onPrimary,
    disabledForegroundColor: ThemePalette.disabledText,
  );
  final buttonStyles = FButtonStyles(
    FVariants(
      primarySizes,
      variants: {
        [FButtonVariant.primary]: primarySizes,
        [FButtonVariant.secondary]: baseButtonStyles.secondary,
        [FButtonVariant.destructive]: baseButtonStyles.destructive,
        [FButtonVariant.outline]: baseButtonStyles.outline,
        [FButtonVariant.ghost]: baseButtonStyles.ghost,
      },
    ),
  );
  return FThemeData(
    colors: colors,
    typography: typography,
    style: style,
    buttonStyles: buttonStyles,
    touch: touch,
    debugLabel: 'Equinox Pro Exchange',
  );
}