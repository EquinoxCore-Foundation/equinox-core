import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:equinox_super_wallet/services/theme_controller.dart';
import 'package:equinox_super_wallet/theme/equinox_design_tokens.dart';
import 'package:equinox_super_wallet/widgets/equinox_3d_surface.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

Widget _buildThemedDashboardHarness() {
  return ValueListenableBuilder<PremiumSkin>(
    valueListenable: ThemeController.skin,
    builder: (context, skin, _) {
      final tokens = ThemeController.designTokensFor(skin);
      return MaterialApp(
        theme: EquinoxThemeBuilder.buildThemeData(tokens),
        home: const Scaffold(
          body: EqxCleanWalletTab(
            initialUsdPrices: <String, double>{
              'BTC': 97000.0,
              'ETH': 3400.0,
              'BNB': 620.0,
            },
          ),
        ),
      );
    },
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  setUp(() {
    ThemeController.skin.value = PremiumSkin.obsidianEmerald;
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  tearDown(() {
    ThemeController.skin.value = PremiumSkin.obsidianEmerald;
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );
  });

  testWidgets(
    '380x600 Chrome Extension popup renders 3D vault, action tiles, and ambient orbs with zero RenderFlex overflow',
    (tester) async {
      await tester.binding.setSurfaceSize(
        EquinoxBreakpoints.chromeExtensionPopupSize,
      );
      addTearDown(() => tester.binding.setSurfaceSize(null));

      await tester.pumpWidget(_buildThemedDashboardHarness());
      await tester.pumpAndSettle();

      expect(tester.takeException(), isNull);
      expect(
        EquinoxBreakpoints.resolve(
          EquinoxBreakpoints.chromeExtensionPopupSize.width,
        ),
        EquinoxPlatformClass.extensionPopup,
      );

      expect(
        find.byKey(const ValueKey('dashboard-ambient-orb-top')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('dashboard-ambient-orb-bottom')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('dashboard-portfolio-vault-card')),
        findsOneWidget,
      );
      expect(find.byType(Interactive3DTiltCard), findsOneWidget);
      expect(
        find.byKey(const ValueKey('dashboard-3d-vault-sculpture')),
        findsOneWidget,
      );
      expect(find.byType(Isometric3DVaultSculpture), findsOneWidget);
      expect(find.byType(Spatial3DActionTile), findsNWidgets(5));
      expect(
        find.byKey(const ValueKey('wallet-testnet-faucet-btn')),
        findsOneWidget,
      );

      // Scroll through the extension popup to verify All Coins & filter chips also render with zero overflow.
      final mobileScrollable = find
          .byWidgetPredicate(
            (w) => w is Scrollable && w.axisDirection == AxisDirection.down,
          )
          .first;
      final hideSmallChip = find.byKey(
        const ValueKey('all-coins-hide-small-toggle'),
      );
      await tester.scrollUntilVisible(
        hideSmallChip,
        180,
        scrollable: mobileScrollable,
      );
      await tester.ensureVisible(hideSmallChip);
      await tester.pumpAndSettle();
      expect(hideSmallChip, findsOneWidget);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    '1280x800 Desktop workstation renders 3D vault, Operations, Top Movers, and Chart with zero RenderFlex overflow',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(1280, 800));
      addTearDown(() => tester.binding.setSurfaceSize(null));

      await tester.pumpWidget(_buildThemedDashboardHarness());
      await tester.pumpAndSettle();

      expect(tester.takeException(), isNull);
      expect(EquinoxBreakpoints.resolve(1280), EquinoxPlatformClass.desktop);

      expect(find.byType(Interactive3DTiltCard), findsOneWidget);
      expect(find.byType(Isometric3DVaultSculpture), findsOneWidget);
      expect(find.byType(Spatial3DActionTile), findsNWidgets(5));
      expect(
        find.byKey(const ValueKey('dashboard-operations-card')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('dashboard-top-movers-card')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('dashboard-pro-candlestick-chart')),
        findsOneWidget,
      );
      expect(find.byType(ArchitecturalGlassCard), findsAtLeastNWidgets(4));
    },
  );

  testWidgets(
    'Interactive3DTiltCard applies Matrix4 perspective tilt on pointer hover and settles cleanly on exit',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(1280, 800));
      addTearDown(() => tester.binding.setSurfaceSize(null));

      await tester.pumpWidget(_buildThemedDashboardHarness());
      await tester.pumpAndSettle();

      final tiltCardFinder = find.byType(Interactive3DTiltCard);
      expect(tiltCardFinder, findsOneWidget);

      final rect = tester.getRect(tiltCardFinder);
      final gesture = await tester.createGesture(kind: PointerDeviceKind.mouse);
      addTearDown(gesture.removePointer);

      await gesture.addPointer(location: rect.center);
      await tester.pump();
      // Move pointer toward top-right quadrant to trigger non-zero 3D tilt
      await gesture.moveTo(Offset(rect.right - 24, rect.top + 24));
      await tester.pumpAndSettle();

      final transformFinder = find.descendant(
        of: tiltCardFinder,
        matching: find.byType(Transform),
      );
      expect(transformFinder, findsWidgets);

      final tiltTransform = tester.widgetList<Transform>(transformFinder).first;
      expect(tiltTransform.transform.entry(3, 2), closeTo(0.0012, 1e-5));
      expect(tiltTransform.transform, isNot(Matrix4.identity()));

      // Hover a Spatial3DActionTile as well
      final buyTileCenter = tester.getCenter(
        find.descendant(
          of: find.byType(Spatial3DActionTile),
          matching: find.text('Buy'),
        ),
      );
      await gesture.moveTo(buyTileCenter);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    'Switching between Obsidian, Gold, and OLED updates context.eqxTokens on ThemeExtension with zero overflow',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(1280, 800));
      addTearDown(() => tester.binding.setSurfaceSize(null));

      await tester.pumpWidget(_buildThemedDashboardHarness());
      await tester.pumpAndSettle();

      BuildContext dashboardContext() =>
          tester.element(find.byType(EqxCleanWalletTab));

      // 1. Default Obsidian
      expect(dashboardContext().eqxTokens.skin, EquinoxSkin.obsidian);
      expect(dashboardContext().eqxTokens.bgCanvas, const Color(0xFF07090E));
      expect(
        dashboardContext().eqxTokens.bgSurfaceElevated,
        const Color(0xFF111622),
      );
      expect(tester.takeException(), isNull);

      // 2. Switch to Gold (Champagne Gold + Deep Bronze Shadows)
      ThemeController.skin.value = PremiumSkin.royalGoldVip;
      await tester.pumpAndSettle();

      expect(dashboardContext().eqxTokens.skin, EquinoxSkin.gold);
      expect(dashboardContext().eqxTokens.bgCanvas, const Color(0xFF0A0908));
      expect(
        dashboardContext().eqxTokens.accentPrimary,
        const Color(0xFFE5C17B),
      );
      expect(tester.takeException(), isNull);

      // 3. Switch to OLED (Pure Black + Platinum Hairline Rim)
      ThemeController.skin.value = PremiumSkin.pureOledStealth;
      await tester.pumpAndSettle();

      expect(dashboardContext().eqxTokens.skin, EquinoxSkin.oled);
      expect(dashboardContext().eqxTokens.bgCanvas, const Color(0xFF000000));
      expect(dashboardContext().eqxTokens.borderWidthHairline, 0.75);
      expect(tester.takeException(), isNull);

      // 4. Switch back to Obsidian
      ThemeController.skin.value = PremiumSkin.obsidianEmerald;
      await tester.pumpAndSettle();
      expect(dashboardContext().eqxTokens.skin, EquinoxSkin.obsidian);
      expect(tester.takeException(), isNull);
    },
  );
}
