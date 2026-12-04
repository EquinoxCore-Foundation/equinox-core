import 'package:flutter/material.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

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
  });

  final Color background;
  final Color surface;
  final Color raisedSurface;
  final Color primary;
  final Color accent;
  final Color onPrimary;
  final Color border;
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
          background: Color(0xFF070A10),
          surface: Color(0xFF131A2A),
          raisedSurface: Color(0xFF0D121F),
          primary: Color(0xFF10B981),
          accent: Color(0xFF7C3AED),
          onPrimary: Color(0xFF070A10),
          border: Colors.white10,
        );
      case PremiumSkin.royalGoldVip:
        return const ThemePalette(
          background: Color(0xFF000000),
          surface: Color(0xFF12100B),
          raisedSurface: Color(0xFF0A0906),
          primary: Color(0xFFD4AF37),
          accent: Color(0xFFF59E0B),
          onPrimary: Color(0xFF000000),
          border: Color(0x3DD4AF37),
        );
      case PremiumSkin.pureOledStealth:
        return const ThemePalette(
          background: Color(0xFF000000),
          surface: Color(0xFF0A0A0A),
          raisedSurface: Color(0xFF050505),
          primary: Color(0xFF06B6D4),
          accent: Colors.white,
          onPrimary: Color(0xFF000000),
          border: Colors.white12,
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
