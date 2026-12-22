import 'dart:math' as math;
import 'dart:ui' show FontFeature, lerpDouble;

import 'package:flutter/material.dart';

/// Supported visual skins for the Equinox Super Wallet design system.
///
/// Mirrors the three architectural themes specified in `DESIGN.md`:
/// - [obsidian]: Default institutional spatial dark (`#07090E` + `#111622` glass,
///   titanium + emerald accents, top-lit specular rim).
/// - [gold]: Private Vault VIP (`#0A0908` warm charcoal, `#E5C17B` brushed
///   champagne gold, deep bronze architectural shadows).
/// - [oled]: Pure battery-saving stealth (`#000000` pure black, crisp
///   silver/platinum hairline rim).
enum EquinoxSkin {
  obsidian,
  gold,
  oled,
}

/// Target device form-factors supported by Equinox Super Wallet.
enum EquinoxPlatformClass {
  /// Chrome Extension popup (`380x600` compact spatial bento).
  extensionPopup,

  /// Mobile touch-first viewport (Android / handheld).
  mobile,

  /// Wide desktop workstation (`width >= 900`).
  desktop,
}

// =============================================================================
// LAYER 1: PRIMITIVE TOKENS
// =============================================================================

/// Raw architectural design primitives (Layer 1).
///
/// UI widgets should prefer semantic tokens via [EquinoxDesignTokens] rather
/// than referencing raw colors directly.
abstract final class EquinoxPrimitives {
  // -- Neutral & Surface Foundations ------------------------------------------
  static const Color obsidian950 = Color(0xFF07090E);
  static const Color obsidian900 = Color(0xFF0B0E16);
  static const Color obsidian875 = Color(0xFF0D111A);
  static const Color obsidian850 = Color(0xFF111622);
  static const Color obsidian825 = Color(0xFF151C2B);
  static const Color obsidian800 = Color(0xFF171E2E);
  static const Color obsidian700 = Color(0xFF1F293D);
  static const Color obsidianInput = Color(0xFF05070B);

  static const Color charcoal950 = Color(0xFF0A0908);
  static const Color charcoal900 = Color(0xFF0E0B08);
  static const Color charcoal875 = Color(0xFF100E0B);
  static const Color charcoal850 = Color(0xFF15120F);
  static const Color charcoal825 = Color(0xFF1B1611);
  static const Color charcoal800 = Color(0xFF1F1A15);
  static const Color charcoal700 = Color(0xFF2B231B);
  static const Color charcoalInput = Color(0xFF070605);

  static const Color oled950 = Color(0xFF000000);
  static const Color oled900 = Color(0xFF030407);
  static const Color oled875 = Color(0xFF05070B);
  static const Color oled850 = Color(0xFF080A0F);
  static const Color oled825 = Color(0xFF0D111A);
  static const Color oled800 = Color(0xFF10141D);
  static const Color oled700 = Color(0xFF181F2D);
  static const Color oledInput = Color(0xFF020305);

  // -- Brand & Metallic Primitives --------------------------------------------
  static const Color emerald400 = Color(0xFF34D399);
  static const Color emerald500 = Color(0xFF00E599);
  static const Color emerald600 = Color(0xFF00C27E);
  static const Color emerald950 = Color(0xFF031911);

  static const Color titanium100 = Color(0xFFF4F7FB);
  static const Color titanium200 = Color(0xFFD7E0EC);
  static const Color titanium300 = Color(0xFFB8C4D4);
  static const Color titanium400 = Color(0xFFA8B3C5);
  static const Color titanium500 = Color(0xFF8391A7);
  static const Color titanium550 = Color(0xFF6D7A8E);
  static const Color titanium600 = Color(0xFF56657F);

  static const Color champagne100 = Color(0xFFFBF7EE);
  static const Color champagne200 = Color(0xFFF0D89C);
  static const Color champagne300 = Color(0xFFE5C17B);
  static const Color champagne400 = Color(0xFFC89F52);
  static const Color champagne500 = Color(0xFFC9BDAA);

  static const Color bronze400 = Color(0xFF9B8E7B);
  static const Color bronze500 = Color(0xFF7A6F5E);
  static const Color bronze600 = Color(0xFF7A5E3B);
  static const Color bronze800 = Color(0xFF5C3D1E);
  static const Color bronze900 = Color(0xFF2E1E0E);
  static const Color bronze950 = Color(0xFF140E05);

  static const Color platinum50 = Color(0xFFFFFFFF);
  static const Color platinum100 = Color(0xFFF1F5F9);
  static const Color platinum200 = Color(0xFFE2E8F0);
  static const Color platinum300 = Color(0xFFCBD5E1);
  static const Color platinum400 = Color(0xFFB4BDCB);
  static const Color platinum450 = Color(0xFF94A3B8);
  static const Color platinum500 = Color(0xFF8A94A6);
  static const Color platinum550 = Color(0xFF727C8E);
  static const Color platinum600 = Color(0xFF5B677B);
  static const Color platinum950 = Color(0xFF090D16);

  static const Color ice400 = Color(0xFF38BDF8);
  static const Color ice950 = Color(0xFF041520);

  // -- Universal Semantic Status Primitives -----------------------------------
  static const Color statusSuccessText = Color(0xFF34D399);
  static const Color statusSuccessFill = Color(0xFF10B981);
  static const Color statusWarningText = Color(0xFFF59E0B);
  static const Color statusWarningOn = Color(0xFF140E05);
  static const Color statusDangerText = Color(0xFFFB7185);
  static const Color statusDangerFill = Color(0xFFE11D48);
  static const Color statusInfoText = Color(0xFF38BDF8);

  // -- Typography Families ----------------------------------------------------
  static const String fontFamilySans = 'Plus Jakarta Sans';
  static const String fontFamilyMono = 'JetBrains Mono';
}

/// 4px architectural spacing scale (Layer 1).
abstract final class EquinoxSpacing {
  static const double s0 = 0;
  static const double s0_5 = 2;
  static const double s1 = 4;
  static const double s1_5 = 6;
  static const double s2 = 8;
  static const double s3 = 12;
  static const double s4 = 16;
  static const double s5 = 20;
  static const double s6 = 24;
  static const double s8 = 32;
  static const double s10 = 40;
  static const double s12 = 48;
  static const double s14 = 56;
  static const double s16 = 64;
}

/// Bento-grid corner radius scale (`16px / 20px / 24px`) (Layer 1).
abstract final class EquinoxRadii {
  static const double xs = 8;
  static const double sm = 12;

  /// Compact bento tiles & Chrome Extension `380x600` cards.
  static const double bentoSm = 16;

  /// Standard bento containers & Android mobile cards.
  static const double bentoMd = 20;

  /// Hero vault cards, Desktop bento showcases & bottom sheets.
  static const double bentoLg = 24;

  static const double pill = 999;

  static const BorderRadius borderXs = BorderRadius.all(Radius.circular(xs));
  static const BorderRadius borderSm = BorderRadius.all(Radius.circular(sm));
  static const BorderRadius borderBentoSm =
      BorderRadius.all(Radius.circular(bentoSm));
  static const BorderRadius borderBentoMd =
      BorderRadius.all(Radius.circular(bentoMd));
  static const BorderRadius borderBentoLg =
      BorderRadius.all(Radius.circular(bentoLg));
  static const BorderRadius borderPill =
      BorderRadius.all(Radius.circular(pill));
}

/// Motion timing and architectural easing curves (Layer 1).
abstract final class EquinoxMotion {
  static const Duration instant = Duration(milliseconds: 80);
  static const Duration fast = Duration(milliseconds: 150);
  static const Duration medium = Duration(milliseconds: 240);
  static const Duration slow = Duration(milliseconds: 360);

  static const Curve architectural = Cubic(0.22, 1.0, 0.36, 1.0);
  static const Curve exit = Cubic(0.4, 0.0, 1.0, 1.0);
}

/// Viewport breakpoints & Chrome Extension popup constraints.
abstract final class EquinoxBreakpoints {
  static const Size chromeExtensionPopupSize = Size(380, 600);
  static const double extensionMaxWidth = 420;
  static const double desktopMinWidth = 900;

  static EquinoxPlatformClass resolve(double width) {
    if (width <= extensionMaxWidth) return EquinoxPlatformClass.extensionPopup;
    if (width < desktopMinWidth) return EquinoxPlatformClass.mobile;
    return EquinoxPlatformClass.desktop;
  }
}

// =============================================================================
// CUSTOM SPECULAR BORDER PAINTER (TOP-LIT ARCHITECTURAL RIM)
// =============================================================================

/// Uniform-width [BoxBorder] that paints a directional [Gradient] stroke,
/// enabling top-lit specular rim lighting on rounded bento cards (`16/20/24px`)
/// without violating Flutter's uniform-border assertion for `borderRadius`.
@immutable
class EquinoxSpecularBorder extends BoxBorder {
  const EquinoxSpecularBorder({
    required this.gradient,
    this.width = 1.0,
  });

  final Gradient gradient;
  final double width;

  @override
  EdgeInsetsGeometry get dimensions => EdgeInsets.all(math.max(0.0, width));

  @override
  bool get isUniform => true;

  @override
  BorderSide get top => BorderSide(
        color:
            gradient.colors.isEmpty ? Colors.transparent : gradient.colors.first,
        width: math.max(0.0, width),
      );

  @override
  BorderSide get bottom => BorderSide(
        color:
            gradient.colors.isEmpty ? Colors.transparent : gradient.colors.last,
        width: math.max(0.0, width),
      );

  @override
  ShapeBorder scale(double t) => EquinoxSpecularBorder(
        gradient: gradient,
        width: math.max(0.0, width * t),
      );

  @override
  ShapeBorder? lerpFrom(ShapeBorder? a, double t) {
    if (a is EquinoxSpecularBorder) {
      final lerpedGradient = Gradient.lerp(a.gradient, gradient, t) ??
          (t < 0.5 ? a.gradient : gradient);
      final lerpedWidth =
          math.max(0.0, lerpDouble(a.width, width, t) ?? width);
      return EquinoxSpecularBorder(
        gradient: lerpedGradient,
        width: lerpedWidth,
      );
    }
    return super.lerpFrom(a, t);
  }

  @override
  ShapeBorder? lerpTo(ShapeBorder? b, double t) {
    if (b is EquinoxSpecularBorder) {
      final lerpedGradient = Gradient.lerp(gradient, b.gradient, t) ??
          (t < 0.5 ? gradient : b.gradient);
      final lerpedWidth =
          math.max(0.0, lerpDouble(width, b.width, t) ?? width);
      return EquinoxSpecularBorder(
        gradient: lerpedGradient,
        width: lerpedWidth,
      );
    }
    return super.lerpTo(b, t);
  }

  @override
  void paint(
    Canvas canvas,
    Rect rect, {
    TextDirection? textDirection,
    BoxShape shape = BoxShape.rectangle,
    BorderRadius? borderRadius,
  }) {
    if (width <= 0 ||
        rect.isEmpty ||
        rect.width <= 0 ||
        rect.height <= 0 ||
        gradient.colors.length < 2) {
      return;
    }

    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = width
      ..shader = gradient.createShader(rect);

    final inset = width / 2.0;
    if (shape == BoxShape.circle) {
      final radius = (rect.shortestSide / 2.0) - inset;
      if (radius > 0) {
        canvas.drawCircle(rect.center, radius, paint);
      }
      return;
    }

    final deflatedRect = rect.deflate(inset);
    if (deflatedRect.isEmpty) return;

    if (borderRadius != null) {
      final rawRRect = borderRadius.resolve(textDirection).toRRect(rect);
      final rrect = rawRRect.deflate(inset);
      final safeRRect = RRect.fromRectAndCorners(
        deflatedRect,
        topLeft: Radius.elliptical(
          math.max(0.0, rrect.tlRadiusX),
          math.max(0.0, rrect.tlRadiusY),
        ),
        topRight: Radius.elliptical(
          math.max(0.0, rrect.trRadiusX),
          math.max(0.0, rrect.trRadiusY),
        ),
        bottomRight: Radius.elliptical(
          math.max(0.0, rrect.brRadiusX),
          math.max(0.0, rrect.brRadiusY),
        ),
        bottomLeft: Radius.elliptical(
          math.max(0.0, rrect.blRadiusX),
          math.max(0.0, rrect.blRadiusY),
        ),
      );
      canvas.drawRRect(safeRRect, paint);
    } else {
      canvas.drawRect(deflatedRect, paint);
    }
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    return other is EquinoxSpecularBorder &&
        other.gradient == gradient &&
        other.width == width;
  }

  @override
  int get hashCode => Object.hash(gradient, width);
}

// =============================================================================
// LAYER 2 & 3 SUB-TOKEN GROUPS
// =============================================================================

/// Semantic typography tokens with mandatory `tabularFigures` on all
/// numeric, financial, price-delta, and hash styles.
@immutable
class EquinoxTypographyTokens {
  const EquinoxTypographyTokens({
    required this.displayHero,
    required this.balanceLarge,
    required this.headingLarge,
    required this.headingMedium,
    required this.titleSmall,
    required this.body,
    required this.numericMedium,
    required this.label,
    required this.numericSmall,
    required this.caption,
    required this.monoHash,
  });

  final TextStyle displayHero;
  final TextStyle balanceLarge;
  final TextStyle headingLarge;
  final TextStyle headingMedium;
  final TextStyle titleSmall;
  final TextStyle body;
  final TextStyle numericMedium;
  final TextStyle label;
  final TextStyle numericSmall;
  final TextStyle caption;
  final TextStyle monoHash;

  static const List<FontFeature> _tabular = <FontFeature>[
    FontFeature.tabularFigures(),
  ];

  factory EquinoxTypographyTokens.fromPalette({
    required Color primaryText,
    required Color secondaryText,
    required Color mutedText,
  }) {
    return EquinoxTypographyTokens(
      displayHero: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 34,
        height: 40 / 34,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.8,
        color: primaryText,
        fontFeatures: _tabular,
      ),
      balanceLarge: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 26,
        height: 32 / 26,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.5,
        color: primaryText,
        fontFeatures: _tabular,
      ),
      headingLarge: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 22,
        height: 28 / 22,
        fontWeight: FontWeight.w600,
        letterSpacing: -0.3,
        color: primaryText,
      ),
      headingMedium: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 18,
        height: 24 / 18,
        fontWeight: FontWeight.w600,
        letterSpacing: -0.2,
        color: primaryText,
      ),
      titleSmall: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 15,
        height: 20 / 15,
        fontWeight: FontWeight.w600,
        letterSpacing: -0.1,
        color: primaryText,
      ),
      body: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 14,
        height: 20 / 14,
        fontWeight: FontWeight.w400,
        letterSpacing: 0,
        color: secondaryText,
      ),
      numericMedium: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 14,
        height: 20 / 14,
        fontWeight: FontWeight.w600,
        letterSpacing: 0,
        color: primaryText,
        fontFeatures: _tabular,
      ),
      label: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 12,
        height: 16 / 12,
        fontWeight: FontWeight.w500,
        letterSpacing: 0.2,
        color: secondaryText,
      ),
      numericSmall: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 12,
        height: 16 / 12,
        fontWeight: FontWeight.w600,
        letterSpacing: 0.1,
        color: primaryText,
        fontFeatures: _tabular,
      ),
      caption: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilySans,
        fontSize: 11,
        height: 14 / 11,
        fontWeight: FontWeight.w500,
        letterSpacing: 0.3,
        color: mutedText,
        fontFeatures: _tabular,
      ),
      monoHash: TextStyle(
        fontFamily: EquinoxPrimitives.fontFamilyMono,
        fontSize: 12,
        height: 16 / 12,
        fontWeight: FontWeight.w500,
        letterSpacing: 0,
        color: secondaryText,
        fontFeatures: _tabular,
      ),
    );
  }

  EquinoxTypographyTokens copyWith({
    TextStyle? displayHero,
    TextStyle? balanceLarge,
    TextStyle? headingLarge,
    TextStyle? headingMedium,
    TextStyle? titleSmall,
    TextStyle? body,
    TextStyle? numericMedium,
    TextStyle? label,
    TextStyle? numericSmall,
    TextStyle? caption,
    TextStyle? monoHash,
  }) {
    return EquinoxTypographyTokens(
      displayHero: displayHero ?? this.displayHero,
      balanceLarge: balanceLarge ?? this.balanceLarge,
      headingLarge: headingLarge ?? this.headingLarge,
      headingMedium: headingMedium ?? this.headingMedium,
      titleSmall: titleSmall ?? this.titleSmall,
      body: body ?? this.body,
      numericMedium: numericMedium ?? this.numericMedium,
      label: label ?? this.label,
      numericSmall: numericSmall ?? this.numericSmall,
      caption: caption ?? this.caption,
      monoHash: monoHash ?? this.monoHash,
    );
  }

  static EquinoxTypographyTokens lerp(
    EquinoxTypographyTokens a,
    EquinoxTypographyTokens b,
    double t,
  ) {
    return EquinoxTypographyTokens(
      displayHero: TextStyle.lerp(a.displayHero, b.displayHero, t)!,
      balanceLarge: TextStyle.lerp(a.balanceLarge, b.balanceLarge, t)!,
      headingLarge: TextStyle.lerp(a.headingLarge, b.headingLarge, t)!,
      headingMedium: TextStyle.lerp(a.headingMedium, b.headingMedium, t)!,
      titleSmall: TextStyle.lerp(a.titleSmall, b.titleSmall, t)!,
      body: TextStyle.lerp(a.body, b.body, t)!,
      numericMedium: TextStyle.lerp(a.numericMedium, b.numericMedium, t)!,
      label: TextStyle.lerp(a.label, b.label, t)!,
      numericSmall: TextStyle.lerp(a.numericSmall, b.numericSmall, t)!,
      caption: TextStyle.lerp(a.caption, b.caption, t)!,
      monoHash: TextStyle.lerp(a.monoHash, b.monoHash, t)!,
    );
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    return other is EquinoxTypographyTokens &&
        other.displayHero == displayHero &&
        other.balanceLarge == balanceLarge &&
        other.headingLarge == headingLarge &&
        other.headingMedium == headingMedium &&
        other.titleSmall == titleSmall &&
        other.body == body &&
        other.numericMedium == numericMedium &&
        other.label == label &&
        other.numericSmall == numericSmall &&
        other.caption == caption &&
        other.monoHash == monoHash;
  }

  @override
  int get hashCode => Object.hash(
        displayHero,
        balanceLarge,
        headingLarge,
        headingMedium,
        titleSmall,
        body,
        numericMedium,
        label,
        numericSmall,
        caption,
        monoHash,
      );
}

/// Layer 3 Component Tokens covering Bento Cards, CTAs, Amount Inputs, and
/// Chrome Extension (`380x600`) Shell geometry.
@immutable
class EquinoxComponentTokens {
  const EquinoxComponentTokens({
    required this.cardPaddingExtension,
    required this.cardPaddingMobile,
    required this.cardPaddingDesktop,
    required this.cardRadiusExtension,
    required this.cardRadiusMobile,
    required this.cardRadiusDesktopHero,
    required this.ctaMinHeightExtension,
    required this.ctaMinHeightMobile,
    required this.ctaMinHeightDesktop,
    required this.ctaRadius,
    required this.inputRadius,
    required this.inputFocusWidth,
    required this.popupHeaderHeight,
    required this.popupDockHeight,
    required this.popupScrollBottomInset,
  });

  final double cardPaddingExtension;
  final double cardPaddingMobile;
  final double cardPaddingDesktop;
  final double cardRadiusExtension;
  final double cardRadiusMobile;
  final double cardRadiusDesktopHero;

  final double ctaMinHeightExtension;
  final double ctaMinHeightMobile;
  final double ctaMinHeightDesktop;
  final double ctaRadius;

  final double inputRadius;
  final double inputFocusWidth;

  final double popupHeaderHeight;
  final double popupDockHeight;
  final double popupScrollBottomInset;

  static const EquinoxComponentTokens standard = EquinoxComponentTokens(
    cardPaddingExtension: EquinoxSpacing.s3,
    cardPaddingMobile: EquinoxSpacing.s4,
    cardPaddingDesktop: EquinoxSpacing.s5,
    cardRadiusExtension: EquinoxRadii.bentoSm,
    cardRadiusMobile: EquinoxRadii.bentoMd,
    cardRadiusDesktopHero: EquinoxRadii.bentoLg,
    ctaMinHeightExtension: 42,
    ctaMinHeightMobile: 48,
    ctaMinHeightDesktop: 44,
    ctaRadius: EquinoxRadii.sm,
    inputRadius: EquinoxRadii.sm,
    inputFocusWidth: 1.5,
    popupHeaderHeight: 52,
    popupDockHeight: 60,
    popupScrollBottomInset: 72,
  );

  EquinoxComponentTokens copyWith({
    double? cardPaddingExtension,
    double? cardPaddingMobile,
    double? cardPaddingDesktop,
    double? cardRadiusExtension,
    double? cardRadiusMobile,
    double? cardRadiusDesktopHero,
    double? ctaMinHeightExtension,
    double? ctaMinHeightMobile,
    double? ctaMinHeightDesktop,
    double? ctaRadius,
    double? inputRadius,
    double? inputFocusWidth,
    double? popupHeaderHeight,
    double? popupDockHeight,
    double? popupScrollBottomInset,
  }) {
    return EquinoxComponentTokens(
      cardPaddingExtension: cardPaddingExtension ?? this.cardPaddingExtension,
      cardPaddingMobile: cardPaddingMobile ?? this.cardPaddingMobile,
      cardPaddingDesktop: cardPaddingDesktop ?? this.cardPaddingDesktop,
      cardRadiusExtension: cardRadiusExtension ?? this.cardRadiusExtension,
      cardRadiusMobile: cardRadiusMobile ?? this.cardRadiusMobile,
      cardRadiusDesktopHero:
          cardRadiusDesktopHero ?? this.cardRadiusDesktopHero,
      ctaMinHeightExtension:
          ctaMinHeightExtension ?? this.ctaMinHeightExtension,
      ctaMinHeightMobile: ctaMinHeightMobile ?? this.ctaMinHeightMobile,
      ctaMinHeightDesktop: ctaMinHeightDesktop ?? this.ctaMinHeightDesktop,
      ctaRadius: ctaRadius ?? this.ctaRadius,
      inputRadius: inputRadius ?? this.inputRadius,
      inputFocusWidth: inputFocusWidth ?? this.inputFocusWidth,
      popupHeaderHeight: popupHeaderHeight ?? this.popupHeaderHeight,
      popupDockHeight: popupDockHeight ?? this.popupDockHeight,
      popupScrollBottomInset:
          popupScrollBottomInset ?? this.popupScrollBottomInset,
    );
  }

  static EquinoxComponentTokens lerp(
    EquinoxComponentTokens a,
    EquinoxComponentTokens b,
    double t,
  ) {
    double nonNegLerp(double x, double y) =>
        math.max(0.0, lerpDouble(x, y, t) ?? x);
    return EquinoxComponentTokens(
      cardPaddingExtension:
          nonNegLerp(a.cardPaddingExtension, b.cardPaddingExtension),
      cardPaddingMobile: nonNegLerp(a.cardPaddingMobile, b.cardPaddingMobile),
      cardPaddingDesktop:
          nonNegLerp(a.cardPaddingDesktop, b.cardPaddingDesktop),
      cardRadiusExtension:
          nonNegLerp(a.cardRadiusExtension, b.cardRadiusExtension),
      cardRadiusMobile: nonNegLerp(a.cardRadiusMobile, b.cardRadiusMobile),
      cardRadiusDesktopHero:
          nonNegLerp(a.cardRadiusDesktopHero, b.cardRadiusDesktopHero),
      ctaMinHeightExtension:
          nonNegLerp(a.ctaMinHeightExtension, b.ctaMinHeightExtension),
      ctaMinHeightMobile:
          nonNegLerp(a.ctaMinHeightMobile, b.ctaMinHeightMobile),
      ctaMinHeightDesktop:
          nonNegLerp(a.ctaMinHeightDesktop, b.ctaMinHeightDesktop),
      ctaRadius: nonNegLerp(a.ctaRadius, b.ctaRadius),
      inputRadius: nonNegLerp(a.inputRadius, b.inputRadius),
      inputFocusWidth: nonNegLerp(a.inputFocusWidth, b.inputFocusWidth),
      popupHeaderHeight: nonNegLerp(a.popupHeaderHeight, b.popupHeaderHeight),
      popupDockHeight: nonNegLerp(a.popupDockHeight, b.popupDockHeight),
      popupScrollBottomInset:
          nonNegLerp(a.popupScrollBottomInset, b.popupScrollBottomInset),
    );
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    return other is EquinoxComponentTokens &&
        other.cardPaddingExtension == cardPaddingExtension &&
        other.cardPaddingMobile == cardPaddingMobile &&
        other.cardPaddingDesktop == cardPaddingDesktop &&
        other.cardRadiusExtension == cardRadiusExtension &&
        other.cardRadiusMobile == cardRadiusMobile &&
        other.cardRadiusDesktopHero == cardRadiusDesktopHero &&
        other.ctaMinHeightExtension == ctaMinHeightExtension &&
        other.ctaMinHeightMobile == ctaMinHeightMobile &&
        other.ctaMinHeightDesktop == ctaMinHeightDesktop &&
        other.ctaRadius == ctaRadius &&
        other.inputRadius == inputRadius &&
        other.inputFocusWidth == inputFocusWidth &&
        other.popupHeaderHeight == popupHeaderHeight &&
        other.popupDockHeight == popupDockHeight &&
        other.popupScrollBottomInset == popupScrollBottomInset;
  }

  @override
  int get hashCode => Object.hash(
        cardPaddingExtension,
        cardPaddingMobile,
        cardPaddingDesktop,
        cardRadiusExtension,
        cardRadiusMobile,
        cardRadiusDesktopHero,
        ctaMinHeightExtension,
        ctaMinHeightMobile,
        ctaMinHeightDesktop,
        ctaRadius,
        inputRadius,
        inputFocusWidth,
        popupHeaderHeight,
        popupDockHeight,
        popupScrollBottomInset,
      );
}

// =============================================================================
// LAYER 2 + 3: THEME EXTENSION
// =============================================================================

/// Complete type-safe [ThemeExtension] implementing the Equinox Super Wallet
/// "3D Architectural & Spatial Luxury" design system across Obsidian, Gold, and
/// OLED skins.
@immutable
class EquinoxDesignTokens extends ThemeExtension<EquinoxDesignTokens> {
  const EquinoxDesignTokens({
    required this.skin,
    required this.bgCanvas,
    required this.bgSurface,
    required this.bgSurfaceElevated,
    required this.bgSurfaceRaised,
    required this.bgSurfaceHover,
    required this.bgInputWell,
    required this.bgGlassOverlay,
    required this.textPrimary,
    required this.textSecondary,
    required this.textMuted,
    required this.textDisabled,
    required this.accentPrimary,
    required this.accentPrimaryEnd,
    required this.onAccentPrimary,
    required this.accentSecondary,
    required this.onAccentSecondary,
    required this.statusSuccessText,
    required this.statusSuccessFill,
    required this.statusWarningText,
    required this.statusDangerText,
    required this.statusDangerFill,
    required this.statusInfoText,
    required this.borderHairline,
    required this.borderSpecularTop,
    required this.borderInteractive,
    required this.borderFocus,
    required this.borderWidthHairline,
    required this.shadowKey,
    required this.shadowAmbient,
    required this.gradientCardSurface,
    required this.gradientPrimaryCta,
    required this.gradientSpecularRim,
    required this.gradientHeroSheen,
    required this.elevationLow,
    required this.elevationMedium,
    required this.elevationHigh,
    required this.elevationCtaGlow,
    required this.typography,
    required this.components,
  });

  final EquinoxSkin skin;

  // -- Surface Hierarchy ------------------------------------------------------
  final Color bgCanvas;
  final Color bgSurface;
  final Color bgSurfaceElevated;
  final Color bgSurfaceRaised;
  final Color bgSurfaceHover;
  final Color bgInputWell;
  final Color bgGlassOverlay;

  // -- Foreground Hierarchy (WCAG AA/AAA Verified) ----------------------------
  final Color textPrimary;
  final Color textSecondary;
  final Color textMuted;
  final Color textDisabled;

  // -- Brand & Metallic Accents -----------------------------------------------
  final Color accentPrimary;
  final Color accentPrimaryEnd;
  final Color onAccentPrimary;
  final Color accentSecondary;
  final Color onAccentSecondary;

  // -- Semantic Status --------------------------------------------------------
  final Color statusSuccessText;
  final Color statusSuccessFill;
  final Color statusWarningText;
  final Color statusDangerText;
  final Color statusDangerFill;
  final Color statusInfoText;

  // -- Borders & Top-Lit Specular Rims ----------------------------------------
  final Color borderHairline;
  final Color borderSpecularTop;
  final Color borderInteractive;
  final Color borderFocus;
  final double borderWidthHairline;

  // -- Shadow Color Bases -----------------------------------------------------
  final Color shadowKey;
  final Color shadowAmbient;

  // -- Architectural Gradients ------------------------------------------------
  final LinearGradient gradientCardSurface;
  final LinearGradient gradientPrimaryCta;
  final LinearGradient gradientSpecularRim;
  final LinearGradient gradientHeroSheen;

  // -- Double-Layer Spatial Elevations ----------------------------------------
  final List<BoxShadow> elevationLow;
  final List<BoxShadow> elevationMedium;
  final List<BoxShadow> elevationHigh;
  final List<BoxShadow> elevationCtaGlow;

  // -- Typography & Component Metrics -----------------------------------------
  final EquinoxTypographyTokens typography;
  final EquinoxComponentTokens components;

  /// Resolves the canonical preset for [skin].
  static EquinoxDesignTokens fromSkin(EquinoxSkin skin) {
    switch (skin) {
      case EquinoxSkin.obsidian:
        return obsidian;
      case EquinoxSkin.gold:
        return gold;
      case EquinoxSkin.oled:
        return oled;
    }
  }

  /// **Obsidian (Default):** `#07090E` canvas, `#111622` elevated glass surface,
  /// Titanium + Emerald accents, top-lit architectural specular rim.
  static final EquinoxDesignTokens obsidian = EquinoxDesignTokens(
    skin: EquinoxSkin.obsidian,
    bgCanvas: EquinoxPrimitives.obsidian950,
    bgSurface: EquinoxPrimitives.obsidian875,
    bgSurfaceElevated: EquinoxPrimitives.obsidian850,
    bgSurfaceRaised: EquinoxPrimitives.obsidian800,
    bgSurfaceHover: EquinoxPrimitives.obsidian700,
    bgInputWell: EquinoxPrimitives.obsidianInput,
    bgGlassOverlay: const Color(0xCC111622),
    textPrimary: EquinoxPrimitives.titanium100,
    textSecondary: EquinoxPrimitives.titanium400,
    textMuted: EquinoxPrimitives.titanium500,
    textDisabled: EquinoxPrimitives.titanium550,
    accentPrimary: EquinoxPrimitives.emerald500,
    accentPrimaryEnd: EquinoxPrimitives.emerald600,
    onAccentPrimary: EquinoxPrimitives.emerald950,
    accentSecondary: EquinoxPrimitives.titanium300,
    onAccentSecondary: EquinoxPrimitives.obsidian950,
    statusSuccessText: EquinoxPrimitives.statusSuccessText,
    statusSuccessFill: EquinoxPrimitives.statusSuccessFill,
    statusWarningText: EquinoxPrimitives.statusWarningText,
    statusDangerText: EquinoxPrimitives.statusDangerText,
    statusDangerFill: EquinoxPrimitives.statusDangerFill,
    statusInfoText: EquinoxPrimitives.statusInfoText,
    borderHairline: const Color(0x1AFFFFFF),
    borderSpecularTop: const Color(0x3DF4F7FB),
    borderInteractive: EquinoxPrimitives.titanium600,
    borderFocus: EquinoxPrimitives.emerald500,
    borderWidthHairline: 1.0,
    shadowKey: const Color(0x9E000000),
    shadowAmbient: const Color(0x5207090E),
    gradientCardSurface: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: <Color>[
        EquinoxPrimitives.obsidian825,
        EquinoxPrimitives.obsidian900,
      ],
    ),
    gradientPrimaryCta: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        EquinoxPrimitives.emerald500,
        EquinoxPrimitives.emerald600,
      ],
    ),
    gradientSpecularRim: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      stops: <double>[0.0, 0.35, 1.0],
      colors: <Color>[
        Color(0x3DF4F7FB),
        Color(0x14B8C4D4),
        Color(0x05FFFFFF),
      ],
    ),
    gradientHeroSheen: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        Color(0x2200E599),
        Color(0x10B8C4D4),
        Color(0x0007090E),
      ],
    ),
    elevationLow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x7A000000),
        offset: Offset(0, 2),
        blurRadius: 6,
      ),
      BoxShadow(
        color: Color(0x3D07090E),
        offset: Offset(0, 8),
        blurRadius: 18,
      ),
    ],
    elevationMedium: const <BoxShadow>[
      BoxShadow(
        color: Color(0x8F000000),
        offset: Offset(0, 4),
        blurRadius: 10,
      ),
      BoxShadow(
        color: Color(0x4D07090E),
        offset: Offset(0, 16),
        blurRadius: 32,
      ),
    ],
    elevationHigh: const <BoxShadow>[
      BoxShadow(
        color: Color(0xA6000000),
        offset: Offset(0, 8),
        blurRadius: 16,
      ),
      BoxShadow(
        color: Color(0x6604060A),
        offset: Offset(0, 24),
        blurRadius: 48,
      ),
    ],
    elevationCtaGlow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x66000000),
        offset: Offset(0, 2),
        blurRadius: 6,
      ),
      BoxShadow(
        color: Color(0x3D00E599),
        offset: Offset(0, 6),
        blurRadius: 16,
      ),
    ],
    typography: EquinoxTypographyTokens.fromPalette(
      primaryText: EquinoxPrimitives.titanium100,
      secondaryText: EquinoxPrimitives.titanium400,
      mutedText: EquinoxPrimitives.titanium500,
    ),
    components: EquinoxComponentTokens.standard,
  );

  /// **Gold:** `#0A0908` warm charcoal canvas, `#E5C17B` brushed champagne gold,
  /// deep bronze double-layer shadows (`#2E1E0E` / `#5C3D1E`).
  static final EquinoxDesignTokens gold = EquinoxDesignTokens(
    skin: EquinoxSkin.gold,
    bgCanvas: EquinoxPrimitives.charcoal950,
    bgSurface: EquinoxPrimitives.charcoal875,
    bgSurfaceElevated: EquinoxPrimitives.charcoal850,
    bgSurfaceRaised: EquinoxPrimitives.charcoal800,
    bgSurfaceHover: EquinoxPrimitives.charcoal700,
    bgInputWell: EquinoxPrimitives.charcoalInput,
    bgGlassOverlay: const Color(0xCC15120F),
    textPrimary: EquinoxPrimitives.champagne100,
    textSecondary: EquinoxPrimitives.champagne500,
    textMuted: EquinoxPrimitives.bronze400,
    textDisabled: EquinoxPrimitives.bronze500,
    accentPrimary: EquinoxPrimitives.champagne300,
    accentPrimaryEnd: EquinoxPrimitives.champagne400,
    onAccentPrimary: EquinoxPrimitives.bronze950,
    accentSecondary: EquinoxPrimitives.champagne200,
    onAccentSecondary: EquinoxPrimitives.bronze950,
    statusSuccessText: EquinoxPrimitives.statusSuccessText,
    statusSuccessFill: EquinoxPrimitives.statusSuccessFill,
    statusWarningText: EquinoxPrimitives.statusWarningText,
    statusDangerText: EquinoxPrimitives.statusDangerText,
    statusDangerFill: EquinoxPrimitives.statusDangerFill,
    statusInfoText: EquinoxPrimitives.statusInfoText,
    borderHairline: const Color(0x29E5C17B),
    borderSpecularTop: const Color(0x4DE5C17B),
    borderInteractive: EquinoxPrimitives.bronze600,
    borderFocus: EquinoxPrimitives.champagne300,
    borderWidthHairline: 1.0,
    shadowKey: const Color(0xA6180F05),
    shadowAmbient: const Color(0x4D5C3D1E),
    gradientCardSurface: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: <Color>[
        EquinoxPrimitives.charcoal825,
        EquinoxPrimitives.charcoal900,
      ],
    ),
    gradientPrimaryCta: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        EquinoxPrimitives.champagne200,
        EquinoxPrimitives.champagne400,
      ],
    ),
    gradientSpecularRim: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      stops: <double>[0.0, 0.35, 1.0],
      colors: <Color>[
        Color(0x4DF0D89C),
        Color(0x1EE5C17B),
        Color(0x085C3D1E),
      ],
    ),
    gradientHeroSheen: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        Color(0x26E5C17B),
        Color(0x145C3D1E),
        Color(0x000A0908),
      ],
    ),
    elevationLow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x80140C04),
        offset: Offset(0, 2),
        blurRadius: 6,
      ),
      BoxShadow(
        color: Color(0x425C3D1E),
        offset: Offset(0, 8),
        blurRadius: 20,
      ),
    ],
    elevationMedium: const <BoxShadow>[
      BoxShadow(
        color: Color(0x99140C04),
        offset: Offset(0, 4),
        blurRadius: 10,
      ),
      BoxShadow(
        color: Color(0x4D5C3D1E),
        offset: Offset(0, 16),
        blurRadius: 34,
      ),
    ],
    elevationHigh: const <BoxShadow>[
      BoxShadow(
        color: Color(0xAD120A03),
        offset: Offset(0, 8),
        blurRadius: 16,
      ),
      BoxShadow(
        color: Color(0x5C5C3D1E),
        offset: Offset(0, 24),
        blurRadius: 48,
      ),
    ],
    elevationCtaGlow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x73140C04),
        offset: Offset(0, 2),
        blurRadius: 6,
      ),
      BoxShadow(
        color: Color(0x3DE5C17B),
        offset: Offset(0, 6),
        blurRadius: 18,
      ),
    ],
    typography: EquinoxTypographyTokens.fromPalette(
      primaryText: EquinoxPrimitives.champagne100,
      secondaryText: EquinoxPrimitives.champagne500,
      mutedText: EquinoxPrimitives.bronze400,
    ),
    components: EquinoxComponentTokens.standard,
  );

  /// **OLED:** `#000000` pure black zero-emission canvas with subtle
  /// silver/platinum hairline rim (`0.75px`).
  static final EquinoxDesignTokens oled = EquinoxDesignTokens(
    skin: EquinoxSkin.oled,
    bgCanvas: EquinoxPrimitives.oled950,
    bgSurface: EquinoxPrimitives.oled875,
    bgSurfaceElevated: EquinoxPrimitives.oled850,
    bgSurfaceRaised: EquinoxPrimitives.oled800,
    bgSurfaceHover: EquinoxPrimitives.oled700,
    bgInputWell: EquinoxPrimitives.oledInput,
    bgGlassOverlay: const Color(0xD9080A0F),
    textPrimary: EquinoxPrimitives.platinum50,
    textSecondary: EquinoxPrimitives.platinum400,
    textMuted: EquinoxPrimitives.platinum500,
    textDisabled: EquinoxPrimitives.platinum550,
    accentPrimary: EquinoxPrimitives.platinum200,
    accentPrimaryEnd: EquinoxPrimitives.platinum450,
    onAccentPrimary: EquinoxPrimitives.platinum950,
    accentSecondary: EquinoxPrimitives.ice400,
    onAccentSecondary: EquinoxPrimitives.ice950,
    statusSuccessText: EquinoxPrimitives.statusSuccessText,
    statusSuccessFill: EquinoxPrimitives.statusSuccessFill,
    statusWarningText: EquinoxPrimitives.statusWarningText,
    statusDangerText: EquinoxPrimitives.statusDangerText,
    statusDangerFill: EquinoxPrimitives.statusDangerFill,
    statusInfoText: EquinoxPrimitives.statusInfoText,
    borderHairline: const Color(0x24E2E8F0),
    borderSpecularTop: const Color(0x38CBD5E1),
    borderInteractive: EquinoxPrimitives.platinum600,
    borderFocus: EquinoxPrimitives.platinum200,
    borderWidthHairline: 0.75,
    shadowKey: const Color(0xCC000000),
    shadowAmbient: const Color(0x1FE2E8F0),
    gradientCardSurface: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: <Color>[
        EquinoxPrimitives.oled825,
        EquinoxPrimitives.oled900,
      ],
    ),
    gradientPrimaryCta: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        EquinoxPrimitives.platinum100,
        EquinoxPrimitives.platinum300,
      ],
    ),
    gradientSpecularRim: const LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      stops: <double>[0.0, 0.35, 1.0],
      colors: <Color>[
        Color(0x38F8FAFC),
        Color(0x1CE2E8F0),
        Color(0x0ACBD5E1),
      ],
    ),
    gradientHeroSheen: const LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        Color(0x1AE2E8F0),
        Color(0x0F38BDF8),
        Color(0x00000000),
      ],
    ),
    elevationLow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x99000000),
        offset: Offset(0, 1),
        blurRadius: 4,
      ),
      BoxShadow(
        color: Color(0x1AE2E8F0),
        offset: Offset.zero,
        blurRadius: 0,
        spreadRadius: 0.5,
      ),
    ],
    elevationMedium: const <BoxShadow>[
      BoxShadow(
        color: Color(0xB3000000),
        offset: Offset(0, 4),
        blurRadius: 12,
      ),
      BoxShadow(
        color: Color(0x1494A3B8),
        offset: Offset(0, 12),
        blurRadius: 24,
      ),
    ],
    elevationHigh: const <BoxShadow>[
      BoxShadow(
        color: Color(0xCC000000),
        offset: Offset(0, 8),
        blurRadius: 18,
      ),
      BoxShadow(
        color: Color(0x1AE2E8F0),
        offset: Offset(0, 20),
        blurRadius: 36,
      ),
    ],
    elevationCtaGlow: const <BoxShadow>[
      BoxShadow(
        color: Color(0x99000000),
        offset: Offset(0, 2),
        blurRadius: 6,
      ),
      BoxShadow(
        color: Color(0x2EE2E8F0),
        offset: Offset(0, 6),
        blurRadius: 16,
      ),
    ],
    typography: EquinoxTypographyTokens.fromPalette(
      primaryText: EquinoxPrimitives.platinum50,
      secondaryText: EquinoxPrimitives.platinum400,
      mutedText: EquinoxPrimitives.platinum500,
    ),
    components: EquinoxComponentTokens.standard,
  );

  // ===========================================================================
  // COMPOSABLE ARCHITECTURAL DECORATIONS
  // ===========================================================================

  /// Builds a spatial bento-card [BoxDecoration] with vertical glass luminance
  /// gradient, top-lit specular rim [EquinoxSpecularBorder], and double-layer
  /// architectural elevation shadow.
  BoxDecoration bentoCardDecoration({
    double radius = EquinoxRadii.bentoMd,
    bool hovered = false,
    bool active = false,
    bool highElevation = false,
  }) {
    final rimGradient = active
        ? LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: <Color>[
              accentPrimary.withValues(alpha: 0.72),
              accentPrimary.withValues(alpha: 0.28),
            ],
          )
        : hovered
            ? LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: <Color>[
                  borderSpecularTop.withValues(
                    alpha: (borderSpecularTop.a * 1.35).clamp(0.0, 1.0),
                  ),
                  borderHairline,
                ],
              )
            : gradientSpecularRim;

    final surfaceGradient = hovered
        ? LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: <Color>[bgSurfaceRaised, bgSurface],
          )
        : gradientCardSurface;

    return BoxDecoration(
      gradient: surfaceGradient,
      borderRadius: BorderRadius.all(Radius.circular(math.max(0.0, radius))),
      border: EquinoxSpecularBorder(
        gradient: rimGradient,
        width: math.max(0.0, active ? 1.25 : borderWidthHairline),
      ),
      boxShadow: <BoxShadow>[
        ...(highElevation ? elevationHigh : elevationMedium),
        if (active)
          BoxShadow(
            color: accentPrimary.withValues(alpha: 0.16),
            blurRadius: 18,
          ),
      ],
    );
  }

  /// Builds a primary CTA [BoxDecoration] with metallic/emerald gradient fill
  /// and crisp disabled state.
  BoxDecoration primaryCtaDecoration({
    double? radius,
    bool hovered = false,
    bool pressed = false,
    bool disabled = false,
  }) {
    final effectiveRadius =
        BorderRadius.all(Radius.circular(radius ?? components.ctaRadius));

    if (disabled) {
      return BoxDecoration(
        color: bgSurfaceRaised,
        borderRadius: effectiveRadius,
        border: Border.all(
          color: borderHairline,
          width: borderWidthHairline,
        ),
      );
    }

    final startColor = pressed
        ? accentPrimaryEnd
        : hovered
            ? Color.lerp(accentPrimary, Colors.white, 0.08)!
            : gradientPrimaryCta.colors.first;

    return BoxDecoration(
      gradient: LinearGradient(
        begin: Alignment.topLeft,
        end: Alignment.bottomRight,
        colors: <Color>[startColor, accentPrimaryEnd],
      ),
      borderRadius: effectiveRadius,
      boxShadow: pressed ? elevationLow : elevationCtaGlow,
    );
  }

  /// Builds a recessed input well [BoxDecoration] meeting WCAG 1.4.11 UI
  /// border contrast (`>= 3.0:1`).
  BoxDecoration inputWellDecoration({
    bool focused = false,
    bool hasError = false,
    double? radius,
  }) {
    final effectiveRadius =
        BorderRadius.all(Radius.circular(radius ?? components.inputRadius));
    final borderColor = hasError
        ? statusDangerText
        : focused
            ? borderFocus
            : borderInteractive;

    return BoxDecoration(
      color: bgInputWell,
      borderRadius: effectiveRadius,
      border: Border.all(
        color: borderColor,
        width: (focused || hasError)
            ? components.inputFocusWidth
            : borderWidthHairline,
      ),
      boxShadow: focused
          ? <BoxShadow>[
              BoxShadow(
                color: (hasError ? statusDangerText : accentPrimary)
                    .withValues(alpha: 0.16),
                blurRadius: 12,
              ),
            ]
          : null,
    );
  }

  // ===========================================================================
  // THEME EXTENSION OVERRIDES
  // ===========================================================================

  @override
  EquinoxDesignTokens copyWith({
    EquinoxSkin? skin,
    Color? bgCanvas,
    Color? bgSurface,
    Color? bgSurfaceElevated,
    Color? bgSurfaceRaised,
    Color? bgSurfaceHover,
    Color? bgInputWell,
    Color? bgGlassOverlay,
    Color? textPrimary,
    Color? textSecondary,
    Color? textMuted,
    Color? textDisabled,
    Color? accentPrimary,
    Color? accentPrimaryEnd,
    Color? onAccentPrimary,
    Color? accentSecondary,
    Color? onAccentSecondary,
    Color? statusSuccessText,
    Color? statusSuccessFill,
    Color? statusWarningText,
    Color? statusDangerText,
    Color? statusDangerFill,
    Color? statusInfoText,
    Color? borderHairline,
    Color? borderSpecularTop,
    Color? borderInteractive,
    Color? borderFocus,
    double? borderWidthHairline,
    Color? shadowKey,
    Color? shadowAmbient,
    LinearGradient? gradientCardSurface,
    LinearGradient? gradientPrimaryCta,
    LinearGradient? gradientSpecularRim,
    LinearGradient? gradientHeroSheen,
    List<BoxShadow>? elevationLow,
    List<BoxShadow>? elevationMedium,
    List<BoxShadow>? elevationHigh,
    List<BoxShadow>? elevationCtaGlow,
    EquinoxTypographyTokens? typography,
    EquinoxComponentTokens? components,
  }) {
    return EquinoxDesignTokens(
      skin: skin ?? this.skin,
      bgCanvas: bgCanvas ?? this.bgCanvas,
      bgSurface: bgSurface ?? this.bgSurface,
      bgSurfaceElevated: bgSurfaceElevated ?? this.bgSurfaceElevated,
      bgSurfaceRaised: bgSurfaceRaised ?? this.bgSurfaceRaised,
      bgSurfaceHover: bgSurfaceHover ?? this.bgSurfaceHover,
      bgInputWell: bgInputWell ?? this.bgInputWell,
      bgGlassOverlay: bgGlassOverlay ?? this.bgGlassOverlay,
      textPrimary: textPrimary ?? this.textPrimary,
      textSecondary: textSecondary ?? this.textSecondary,
      textMuted: textMuted ?? this.textMuted,
      textDisabled: textDisabled ?? this.textDisabled,
      accentPrimary: accentPrimary ?? this.accentPrimary,
      accentPrimaryEnd: accentPrimaryEnd ?? this.accentPrimaryEnd,
      onAccentPrimary: onAccentPrimary ?? this.onAccentPrimary,
      accentSecondary: accentSecondary ?? this.accentSecondary,
      onAccentSecondary: onAccentSecondary ?? this.onAccentSecondary,
      statusSuccessText: statusSuccessText ?? this.statusSuccessText,
      statusSuccessFill: statusSuccessFill ?? this.statusSuccessFill,
      statusWarningText: statusWarningText ?? this.statusWarningText,
      statusDangerText: statusDangerText ?? this.statusDangerText,
      statusDangerFill: statusDangerFill ?? this.statusDangerFill,
      statusInfoText: statusInfoText ?? this.statusInfoText,
      borderHairline: borderHairline ?? this.borderHairline,
      borderSpecularTop: borderSpecularTop ?? this.borderSpecularTop,
      borderInteractive: borderInteractive ?? this.borderInteractive,
      borderFocus: borderFocus ?? this.borderFocus,
      borderWidthHairline: borderWidthHairline ?? this.borderWidthHairline,
      shadowKey: shadowKey ?? this.shadowKey,
      shadowAmbient: shadowAmbient ?? this.shadowAmbient,
      gradientCardSurface: gradientCardSurface ?? this.gradientCardSurface,
      gradientPrimaryCta: gradientPrimaryCta ?? this.gradientPrimaryCta,
      gradientSpecularRim: gradientSpecularRim ?? this.gradientSpecularRim,
      gradientHeroSheen: gradientHeroSheen ?? this.gradientHeroSheen,
      elevationLow: elevationLow ?? this.elevationLow,
      elevationMedium: elevationMedium ?? this.elevationMedium,
      elevationHigh: elevationHigh ?? this.elevationHigh,
      elevationCtaGlow: elevationCtaGlow ?? this.elevationCtaGlow,
      typography: typography ?? this.typography,
      components: components ?? this.components,
    );
  }

  @override
  EquinoxDesignTokens lerp(
    covariant ThemeExtension<EquinoxDesignTokens>? other,
    double t,
  ) {
    if (other is! EquinoxDesignTokens) return this;
    return EquinoxDesignTokens(
      skin: t < 0.5 ? skin : other.skin,
      bgCanvas: Color.lerp(bgCanvas, other.bgCanvas, t)!,
      bgSurface: Color.lerp(bgSurface, other.bgSurface, t)!,
      bgSurfaceElevated:
          Color.lerp(bgSurfaceElevated, other.bgSurfaceElevated, t)!,
      bgSurfaceRaised: Color.lerp(bgSurfaceRaised, other.bgSurfaceRaised, t)!,
      bgSurfaceHover: Color.lerp(bgSurfaceHover, other.bgSurfaceHover, t)!,
      bgInputWell: Color.lerp(bgInputWell, other.bgInputWell, t)!,
      bgGlassOverlay: Color.lerp(bgGlassOverlay, other.bgGlassOverlay, t)!,
      textPrimary: Color.lerp(textPrimary, other.textPrimary, t)!,
      textSecondary: Color.lerp(textSecondary, other.textSecondary, t)!,
      textMuted: Color.lerp(textMuted, other.textMuted, t)!,
      textDisabled: Color.lerp(textDisabled, other.textDisabled, t)!,
      accentPrimary: Color.lerp(accentPrimary, other.accentPrimary, t)!,
      accentPrimaryEnd:
          Color.lerp(accentPrimaryEnd, other.accentPrimaryEnd, t)!,
      onAccentPrimary: Color.lerp(onAccentPrimary, other.onAccentPrimary, t)!,
      accentSecondary: Color.lerp(accentSecondary, other.accentSecondary, t)!,
      onAccentSecondary:
          Color.lerp(onAccentSecondary, other.onAccentSecondary, t)!,
      statusSuccessText:
          Color.lerp(statusSuccessText, other.statusSuccessText, t)!,
      statusSuccessFill:
          Color.lerp(statusSuccessFill, other.statusSuccessFill, t)!,
      statusWarningText:
          Color.lerp(statusWarningText, other.statusWarningText, t)!,
      statusDangerText:
          Color.lerp(statusDangerText, other.statusDangerText, t)!,
      statusDangerFill:
          Color.lerp(statusDangerFill, other.statusDangerFill, t)!,
      statusInfoText: Color.lerp(statusInfoText, other.statusInfoText, t)!,
      borderHairline: Color.lerp(borderHairline, other.borderHairline, t)!,
      borderSpecularTop:
          Color.lerp(borderSpecularTop, other.borderSpecularTop, t)!,
      borderInteractive:
          Color.lerp(borderInteractive, other.borderInteractive, t)!,
      borderFocus: Color.lerp(borderFocus, other.borderFocus, t)!,
      borderWidthHairline: math.max(
        0.0,
        lerpDouble(borderWidthHairline, other.borderWidthHairline, t) ??
            borderWidthHairline,
      ),
      shadowKey: Color.lerp(shadowKey, other.shadowKey, t) ?? shadowKey,
      shadowAmbient:
          Color.lerp(shadowAmbient, other.shadowAmbient, t) ?? shadowAmbient,
      gradientCardSurface:
          LinearGradient.lerp(gradientCardSurface, other.gradientCardSurface, t) ??
              (t < 0.5 ? gradientCardSurface : other.gradientCardSurface),
      gradientPrimaryCta:
          LinearGradient.lerp(gradientPrimaryCta, other.gradientPrimaryCta, t) ??
              (t < 0.5 ? gradientPrimaryCta : other.gradientPrimaryCta),
      gradientSpecularRim:
          LinearGradient.lerp(gradientSpecularRim, other.gradientSpecularRim, t) ??
              (t < 0.5 ? gradientSpecularRim : other.gradientSpecularRim),
      gradientHeroSheen:
          LinearGradient.lerp(gradientHeroSheen, other.gradientHeroSheen, t) ??
              (t < 0.5 ? gradientHeroSheen : other.gradientHeroSheen),
      elevationLow:
          BoxShadow.lerpList(elevationLow, other.elevationLow, t) ??
              const <BoxShadow>[],
      elevationMedium:
          BoxShadow.lerpList(elevationMedium, other.elevationMedium, t) ??
              const <BoxShadow>[],
      elevationHigh:
          BoxShadow.lerpList(elevationHigh, other.elevationHigh, t) ??
              const <BoxShadow>[],
      elevationCtaGlow:
          BoxShadow.lerpList(elevationCtaGlow, other.elevationCtaGlow, t) ??
              const <BoxShadow>[],
      typography: EquinoxTypographyTokens.lerp(typography, other.typography, t),
      components: EquinoxComponentTokens.lerp(components, other.components, t),
    );
  }
}

// =============================================================================
// RESPONSIVE PLATFORM LAYOUT RESOLVER
// =============================================================================

/// Resolved bento layout metrics for Desktop, Android Mobile, and Chrome
/// Extension (`380x600`) popup viewports.
@immutable
class EquinoxPlatformLayout {
  const EquinoxPlatformLayout({
    required this.platformClass,
    required this.screenGutter,
    required this.bentoGap,
    required this.cardRadius,
    required this.heroRadius,
    required this.cardPadding,
    required this.ctaMinHeight,
    required this.minTouchTarget,
  });

  final EquinoxPlatformClass platformClass;
  final double screenGutter;
  final double bentoGap;
  final double cardRadius;
  final double heroRadius;
  final double cardPadding;
  final double ctaMinHeight;
  final double minTouchTarget;

  factory EquinoxPlatformLayout.fromWidth(
    double width, {
    EquinoxComponentTokens components = EquinoxComponentTokens.standard,
  }) {
    final platformClass = EquinoxBreakpoints.resolve(width);
    switch (platformClass) {
      case EquinoxPlatformClass.extensionPopup:
        return EquinoxPlatformLayout(
          platformClass: platformClass,
          screenGutter: EquinoxSpacing.s3,
          bentoGap: EquinoxSpacing.s2,
          cardRadius: components.cardRadiusExtension,
          heroRadius: EquinoxRadii.bentoMd,
          cardPadding: components.cardPaddingExtension,
          ctaMinHeight: components.ctaMinHeightExtension,
          minTouchTarget: 42,
        );
      case EquinoxPlatformClass.mobile:
        return EquinoxPlatformLayout(
          platformClass: platformClass,
          screenGutter: EquinoxSpacing.s4,
          bentoGap: EquinoxSpacing.s3,
          cardRadius: components.cardRadiusMobile,
          heroRadius: EquinoxRadii.bentoLg,
          cardPadding: components.cardPaddingMobile,
          ctaMinHeight: components.ctaMinHeightMobile,
          minTouchTarget: 48,
        );
      case EquinoxPlatformClass.desktop:
        return EquinoxPlatformLayout(
          platformClass: platformClass,
          screenGutter: EquinoxSpacing.s6,
          bentoGap: EquinoxSpacing.s4,
          cardRadius: components.cardRadiusMobile,
          heroRadius: components.cardRadiusDesktopHero,
          cardPadding: components.cardPaddingDesktop,
          ctaMinHeight: components.ctaMinHeightDesktop,
          minTouchTarget: 44,
        );
    }
  }
}

// =============================================================================
// THEME BUILDER & CONTEXT EXTENSIONS
// =============================================================================

/// Helper for assembling a Material 3 [ThemeData] pre-populated with
/// [EquinoxDesignTokens].
abstract final class EquinoxThemeBuilder {
  static ThemeData buildThemeData(EquinoxDesignTokens tokens) {
    final colorScheme = ColorScheme.dark(
      surface: tokens.bgSurface,
      primary: tokens.accentPrimary,
      onPrimary: tokens.onAccentPrimary,
      secondary: tokens.accentSecondary,
      onSecondary: tokens.onAccentSecondary,
      error: tokens.statusDangerText,
      onError: EquinoxPrimitives.platinum50,
      outline: tokens.borderInteractive,
      outlineVariant: tokens.borderHairline,
    );

    return ThemeData(
      useMaterial3: true,
      brightness: Brightness.dark,
      fontFamily: EquinoxPrimitives.fontFamilySans,
      scaffoldBackgroundColor: tokens.bgCanvas,
      canvasColor: tokens.bgCanvas,
      cardColor: tokens.bgSurfaceElevated,
      dividerColor: tokens.borderHairline,
      colorScheme: colorScheme,
      extensions: <ThemeExtension<dynamic>>[tokens],
    );
  }
}

/// Ergonomic [BuildContext] accessors for [EquinoxDesignTokens] and
/// [EquinoxPlatformLayout].
extension EquinoxDesignContext on BuildContext {
  /// Returns the active [EquinoxDesignTokens] from the nearest [Theme],
  /// falling back to [EquinoxDesignTokens.obsidian] if unregistered.
  EquinoxDesignTokens get eqxTokens =>
      Theme.of(this).extension<EquinoxDesignTokens>() ??
      EquinoxDesignTokens.obsidian;

  /// Resolves adaptive bento spacing & radii (`16 / 20 / 24`) for the current
  /// viewport width (Desktop, Android, or Chrome Extension `380x600`).
  EquinoxPlatformLayout get eqxLayout => EquinoxPlatformLayout.fromWidth(
        MediaQuery.sizeOf(this).width,
        components: eqxTokens.components,
      );
}
