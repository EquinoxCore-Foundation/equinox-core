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
          background: Color(0xFF09090B),
          surface: Color(0xFF111318),
          raisedSurface: Color(0xFF181B22),
          primary: Color(0xFF10B981),
          accent: Color(0xFF8B5CF6),
          onPrimary: Color(0xFF052E16),
          border: Color(0xFF27272A),
        );
      case PremiumSkin.royalGoldVip:
        return const ThemePalette(
          background: Color(0xFF09090B),
          surface: Color(0xFF14120D),
          raisedSurface: Color(0xFF1C1912),
          primary: Color(0xFFD4AF37),
          accent: Color(0xFFF59E0B),
          onPrimary: Color(0xFF09090B),
          border: Color(0x40D4AF37),
        );
      case PremiumSkin.pureOledStealth:
        return const ThemePalette(
          background: Color(0xFF000000),
          surface: Color(0xFF0B0B0D),
          raisedSurface: Color(0xFF141418),
          primary: Color(0xFF06B6D4),
          accent: Color(0xFFE4E4E7),
          onPrimary: Color(0xFF000000),
          border: Color(0xFF27272A),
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