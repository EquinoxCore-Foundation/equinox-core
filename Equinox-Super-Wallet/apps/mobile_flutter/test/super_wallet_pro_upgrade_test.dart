import 'dart:convert';
import 'dart:typed_data';

import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/eqx_swap_screen.dart';
import 'package:equinox_super_wallet/screens/portfolio_analytics_screen.dart';
import 'package:equinox_super_wallet/services/canonical_asset_registry.dart';
import 'package:equinox_super_wallet/services/multichain_wallet_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:equinox_super_wallet/services/portfolio_analytics_service.dart';
import 'package:equinox_super_wallet/services/swap_validation_service.dart';
import 'package:equinox_super_wallet/services/theme_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  setUp(() {
    ThemeController.skin.value = PremiumSkin.obsidianEmerald;
    EqxMultiChainVault.lockVault();
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  tearDown(() {
    ThemeController.skin.value = PremiumSkin.obsidianEmerald;
    EqxMultiChainVault.lockVault();
  });

  group('CanonicalAssetRegistry', () {
    test(
        'always normalizes Polkadot (including legacy USDT Polka alias) to Polkadot (DOT), Polkadot Network, DOT / USDT',
        () {
      final inputs = [
        (chainName: 'Polkadot', symbol: 'DOT', query: null),
        (chainName: 'Polkadot Network', symbol: 'DOT', query: null),
        (chainName: 'USDT Polka', symbol: 'USDT', query: null),
        (chainName: null, symbol: 'DOT', query: 'polka'),
        (chainName: null, symbol: null, query: 'Polkadot'),
      ];

      for (final input in inputs) {
        final spec = CanonicalAssetRegistry.resolve(
          chainName: input.chainName,
          symbol: input.symbol,
          query: input.query,
        );
        expect(spec.symbol, 'DOT');
        expect(spec.displayName, 'Polkadot');
        expect(spec.titleWithSymbol(), 'Polkadot (DOT)');
        expect(spec.nativeNetwork, 'Polkadot Network');
        expect(spec.defaultBase, 'DOT');
        expect(spec.defaultQuote, 'USDT');
        expect(spec.defaultPair, 'DOT / USDT');
        expect(spec.chainBadge, 'Polkadot');
        expect(spec.titleWithSymbol(), isNot(contains('USDT Polka')));
      }
    });

    test('network filter chips and search match Polkadot and all core chains',
        () {
      final labels = CanonicalAssetRegistry.networkFilterChips
          .map((c) => c.label)
          .toList();
      expect(
        labels,
        containsAll([
          'All Networks',
          'Equinox',
          'Bitcoin',
          'Ethereum',
          'Solana',
          'Polkadot',
        ]),
      );

      expect(
        CanonicalAssetRegistry.matchesFilter(
          spec: CanonicalAssetRegistry.polkadot,
          filterKeyOrGroup: 'Polkadot',
        ),
        isTrue,
      );
      expect(
        CanonicalAssetRegistry.matchesFilter(
          spec: CanonicalAssetRegistry.polkadot,
          filterKeyOrGroup: 'Ethereum',
        ),
        isFalse,
      );
      expect(
        CanonicalAssetRegistry.matchesSearch(
          spec: CanonicalAssetRegistry.polkadot,
          query: 'DOT / USDT',
        ),
        isTrue,
      );
    });

    test('derives deterministic Polkadot SS58 address from BIP-39 seed', () {
      final dot1 = MultichainWalletService.derivePolkadotAccount(testMnemonic);
      final dot2 = MultichainWalletService.derivePolkadotAccount(testMnemonic);
      expect(dot1.address, equals(dot2.address));
      expect(dot1.address, startsWith('1'));
      expect(dot1.publicKeyHex, hasLength(64));
    });
  });

  group('PortfolioAnalyticsService', () {
    final samplePositions = [
      const PortfolioPosition(
        asset: CanonicalAssetRegistry.bitcoin,
        quantity: 0.1,
        avgCostUsd: 80000.0,
        currentPriceUsd: 96000.0,
        change24hPct: 2.0,
        bucket: PortfolioBucket.spot,
      ),
      const PortfolioPosition(
        asset: CanonicalAssetRegistry.polkadot,
        quantity: 100.0,
        avgCostUsd: 8.0,
        currentPriceUsd: 6.0,
        change24hPct: -5.0,
        bucket: PortfolioBucket.lp,
      ),
      const PortfolioPosition(
        asset: CanonicalAssetRegistry.equinox,
        quantity: 100000.0,
        avgCostUsd: 0.01,
        currentPriceUsd: 0.015,
        change24hPct: 5.0,
        bucket: PortfolioBucket.timelock,
      ),
    ];

    test(
        'computes net PnL (\$ and %), asset allocation %, best/worst performer, and timeframe curves',
        () {
      // BTC: value 9600, cost 8000 (+1600, +20%)
      // DOT: value 600, cost 800 (-200, -25%)
      // EQX: value 1500, cost 1000 (+500, +50%)
      // Total value = 11700, total cost = 9800, net PnL = +1900 (+19.3877%)
      final snap = PortfolioAnalyticsService.analyze(
        positions: samplePositions,
        timeframe: PortfolioTimeframe.d30,
      );

      expect(snap.totalValueUsd, closeTo(11700.0, 1e-6));
      expect(snap.totalCostBasisUsd, closeTo(9800.0, 1e-6));
      expect(snap.netPnlUsd, closeTo(1900.0, 1e-6));
      expect(snap.netPnlPct, closeTo((1900.0 / 9800.0) * 100.0, 1e-6));

      final pctSum = snap.allocations.fold<double>(
        0.0,
        (acc, s) => acc + s.percentage,
      );
      expect(pctSum, closeTo(100.0, 1e-6));
      expect(snap.allocations.first.asset.symbol, 'BTC');

      expect(snap.bestPerformer?.asset.symbol, 'EQX');
      expect(snap.bestPerformer?.unrealizedPnlPct, closeTo(50.0, 1e-6));
      expect(snap.worstPerformer?.asset.symbol, 'DOT');
      expect(snap.worstPerformer?.unrealizedPnlPct, closeTo(-25.0, 1e-6));

      for (final tf in PortfolioTimeframe.values) {
        final curve = PortfolioAnalyticsService.buildEquityCurve(
          currentTotalUsd: snap.totalValueUsd,
          totalCostBasisUsd: snap.totalCostBasisUsd,
          timeframe: tf,
        );
        expect(curve, hasLength(tf.sampleCount));
        expect(curve.last.valueUsd, closeTo(snap.totalValueUsd, 1e-6));
      }
    });

    test('formats USD, INR, EQX currencies, privacy mask, and hero dual unit',
        () {
      expect(
        PortfolioAnalyticsService.formatCurrencyFromUsd(
          100.0,
          FiatDisplayCurrency.usd,
        ),
        '\$100.00',
      );
      expect(
        PortfolioAnalyticsService.formatCurrencyFromUsd(
          100.0,
          FiatDisplayCurrency.inr,
        ),
        '₹8,450.00',
      );
      expect(
        PortfolioAnalyticsService.formatCurrencyFromUsd(
          15.0,
          FiatDisplayCurrency.eqx,
          eqxPriceUsd: 0.015,
          eqxTicker: 'EQX',
        ),
        '1,000.00 EQX',
      );
      expect(
        PortfolioAnalyticsService.formatCurrencyFromUsd(
          100.0,
          FiatDisplayCurrency.usd,
          hidden: true,
        ),
        '••••••',
      );

      final hero = PortfolioAnalyticsService.computeHeroSummary(
        positions: samplePositions,
        eqxAvailableAtomic: BigInt.from(150000000),
        eqxLockedAtomic: BigInt.from(50000000),
        isTestnet: false,
        eqxSymbol: 'EQX',
      );
      expect(hero.availableUsd, closeTo(9600.0, 1e-6));
      expect(hero.lockedLpUsd, closeTo(2100.0, 1e-6));
      expect(hero.totalUsd, closeTo(11700.0, 1e-6));
      expect(hero.formattedDualEqx(), '2.00000000 EQX (200,000,000 eqi)');
      expect(hero.formattedDualEqx(hidden: true), '••••••');
    });
  });

  group('SwapValidationService', () {
    test('blocks same-token pairs including testnet aliases', () {
      expect(SwapValidationService.isSameTokenPair('DOT', 'DOT'), isTrue);
      expect(SwapValidationService.isSameTokenPair('EQX', 'tEQX'), isTrue);
      expect(SwapValidationService.isSameTokenPair('USDT', 'tUSDT'), isTrue);
      expect(SwapValidationService.isSameTokenPair('DOT', 'USDT'), isFalse);

      final sameRes = SwapValidationService.validateSwap(
        fromSymbol: 'DOT',
        toSymbol: 'DOT',
        amountText: '10',
        slippagePct: 0.5,
      );
      expect(sameRes.isValid, isFalse);
      expect(sameRes.isSameTokenPair, isTrue);
      expect(sameRes.errorMessage, contains('Same-token pair'));
    });

    test('validates amounts, slippage bounds, min received, and impact bands',
        () {
      expect(
        SwapValidationService.validateSwap(
          fromSymbol: 'DOT',
          toSymbol: 'USDT',
          amountText: '0',
          slippagePct: 0.5,
        ).isValid,
        isFalse,
      );
      expect(
        SwapValidationService.validateSwap(
          fromSymbol: 'DOT',
          toSymbol: 'USDT',
          amountText: '50',
          slippagePct: 0.5,
          availableBalance: 25,
        ).isValid,
        isFalse,
      );
      expect(
        SwapValidationService.validateSwap(
          fromSymbol: 'DOT',
          toSymbol: 'USDT',
          amountText: '10',
          slippagePct: 0.5,
          availableBalance: 25,
        ).isValid,
        isTrue,
      );

      expect(
        SwapValidationService.computeMinimumReceived(100.0, 0.5),
        closeTo(99.5, 1e-9),
      );
      expect(
        SwapValidationService.classifyPriceImpact(1.2),
        PriceImpactSeverity.normal,
      );
      expect(
        SwapValidationService.classifyPriceImpact(3.4),
        PriceImpactSeverity.warning,
      );
      expect(
        SwapValidationService.classifyPriceImpact(5.5),
        PriceImpactSeverity.critical,
      );
    });

    test('builds and verifies Ed25519 EQX_DEFI_AUTH_V1 signature', () {
      final seed32 = Uint8List.fromList(List<int>.generate(32, (i) => i + 7));
      final auth = SwapValidationService.buildDefiAuthPreview(
        chainId: 9333,
        fromSymbol: 'DOT',
        toSymbol: 'USDT',
        amountIn: 15.0,
        minOutput: 107.46,
        slippagePct: 0.5,
        hookId: 'standard',
        signerAddress: 'teqx1signer',
        signingSeed32: seed32,
      );

      expect(auth.domain, 'EQX_DEFI_AUTH_V1');
      expect(auth.canonicalPayload, startsWith('EQX_DEFI_AUTH_V1|'));
      expect(auth.isSignedWithVaultKey, isTrue);
      expect(auth.signatureHex, hasLength(128));
      expect(SwapValidationService.verifyDefiAuthSignature(auth), isTrue);
    });
  });

  group('Upgraded Screens Widget Checks', () {
    testWidgets(
        'Dashboard Hero Balance & All Coins support Currency Switcher, Privacy Eye, Filters, Hide Small, Favorites ★, Manage Coins, and Polkadot canonical detail',
        (tester) async {
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.binding.setSurfaceSize(const Size(480, 1000));

      EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
      final mockClient = MockClient((req) async {
        final decoded = jsonDecode(req.body) as Map<String, dynamic>;
        final method = decoded['method'] as String;
        if (method == 'eqx_getBalance') {
          return http.Response(
            jsonEncode({
              'jsonrpc': '2.0',
              'id': decoded['id'],
              'result': {
                'balance_atomic': '1500000000',
                'balance_eqx': '15.00000000',
              },
            }),
            200,
          );
        }
        return http.Response(
          jsonEncode({'jsonrpc': '2.0', 'id': decoded['id'], 'result': {}}),
          200,
        );
      });

      NetworkController.instance.resetForTesting(
        network: EquinoxNetwork.testnet,
        backgroundPollingEnabled: true,
      );

      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: EqxCleanWalletTab(
              eqxHttpClient: mockClient,
              initialUsdPrices: const {
                'BTC': 97000.0,
                'ETH': 3400.0,
                'SOL': 240.0,
                'DOT': 7.20,
                'TON': 6.50,
              },
            ),
          ),
        ),
      );
      await tester.pump();
      for (var i = 0; i < 30; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 50)),
        );
        await tester.pump();
        if (find.text('Polkadot (DOT)').evaluate().isNotEmpty) {
          break;
        }
      }

      // Hero controls: Currency Switcher + Dual-Unit + Available/Locked + 4 quick actions
      expect(find.byKey(const ValueKey('dashboard-currency-USD')), findsOneWidget);
      expect(find.byKey(const ValueKey('dashboard-currency-INR')), findsOneWidget);
      expect(find.byKey(const ValueKey('dashboard-currency-EQX')), findsOneWidget);
      expect(find.byKey(const ValueKey('dashboard-dual-unit-eqx')), findsOneWidget);
      expect(
        find.byKey(const ValueKey('dashboard-available-locked-row')),
        findsOneWidget,
      );
      for (final action in const ['Send', 'Receive', 'Swap', 'LP']) {
        expect(find.byKey(ValueKey('hero-quick-$action')), findsOneWidget);
      }

      // Privacy Eye masks balance
      await tester.tap(find.byKey(const ValueKey('dashboard-privacy-eye-btn')));
      await tester.pump();
      expect(find.text('••••••'), findsWidgets);

      // Unmask and filter to Polkadot -> opens Canonical Polkadot detail sheet
      await tester.tap(find.byKey(const ValueKey('dashboard-privacy-eye-btn')));
      await tester.pump();

      final mobileScrollable = find
          .byWidgetPredicate(
            (w) => w is Scrollable && w.axisDirection == AxisDirection.down,
          )
          .first;
      final dotFilter =
          find.byKey(const ValueKey('dashboard-chain-filter-Polkadot'));
      await tester.scrollUntilVisible(
        dotFilter,
        200,
        scrollable: mobileScrollable,
      );
      await tester.ensureVisible(dotFilter);
      await tester.pumpAndSettle();
      final chipScrollable = find.descendant(
        of: find.byKey(const ValueKey('dashboard-chain-filter-scroll')),
        matching: find.byType(Scrollable),
      );
      if (chipScrollable.evaluate().isNotEmpty) {
        for (var i = 0; i < 8; i++) {
          final box = tester.renderObject<RenderBox>(dotFilter);
          final pos = box.localToGlobal(Offset.zero);
          if (pos.dx >= 16 && pos.dx + box.size.width <= 464) break;
          await tester.drag(
            chipScrollable,
            Offset(pos.dx < 16 ? 140 : -140, 0),
          );
          await tester.pumpAndSettle();
        }
      }
      await tester.tap(dotFilter);
      await tester.pumpAndSettle();

      expect(find.text('Polkadot (DOT)'), findsOneWidget);
      expect(find.text('USDT Polka'), findsNothing);

      // Open Polkadot detail sheet and verify canonical identity + DOT / USDT pair
      final dotRowFinder = find.text('Polkadot (DOT)');
      await tester.ensureVisible(dotRowFinder);
      await tester.pumpAndSettle();
      await tester.tap(dotRowFinder);
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('asset-detail-title')), findsOneWidget);
      expect(find.text('Polkadot Network'), findsWidgets);
      expect(find.text('DOT / USDT'), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets(
        'Pro Swap renders Sell/Buy, 25/50/75/MAX, Auto/Manual Slippage, Price Impact warnings, EQX_DEFI_AUTH_V1 preview, and blocks same-token pairs',
        (tester) async {
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.binding.setSurfaceSize(const Size(600, 1200));

      final seed32 = Uint8List.fromList(List<int>.generate(32, (i) => i + 3));

      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: EqxSwapScreen(
              initialFromSymbol: 'DOT',
              initialToSymbol: 'USDT',
              initialAmount: '10',
              initialBalances: const {'DOT': 200.0, 'USDT': 500.0},
              initialSigningSeed32: seed32,
              initialPriceImpactOverridePct: 5.8,
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Sell'), findsOneWidget);
      expect(find.text('Buy'), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-pct-25%')), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-pct-50%')), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-pct-75%')), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-pct-MAX')), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-slippage-auto')), findsOneWidget);
      expect(find.byKey(const ValueKey('swap-slippage-manual')), findsOneWidget);
      final swapScrollable = find
          .byWidgetPredicate(
            (w) => w is Scrollable && w.axisDirection == AxisDirection.down,
          )
          .first;
      final criticalBanner = find.byKey(
        const ValueKey('swap-price-impact-critical'),
      );
      await tester.scrollUntilVisible(
        criticalBanner,
        200,
        scrollable: swapScrollable,
      );
      expect(criticalBanner, findsOneWidget);
      final defiAuthCard = find.byKey(
        const ValueKey('swap-defi-auth-preview'),
      );
      await tester.scrollUntilVisible(
        defiAuthCard,
        200,
        scrollable: swapScrollable,
      );
      expect(defiAuthCard, findsOneWidget);
      expect(find.text('EQX_DEFI_AUTH_V1'), findsOneWidget);

      // Tap 50% shortcut on DOT (200 * 0.5 = 100)
      final pct50 = find.byKey(const ValueKey('swap-pct-50%'));
      await tester.ensureVisible(pct50);
      await tester.pumpAndSettle();
      await tester.tap(pct50);
      await tester.pumpAndSettle();
      expect(find.text('100'), findsWidgets);

      // Same-token pair must be blocked cleanly
      await tester.pumpWidget(
        const MaterialApp(
          home: Scaffold(
            body: EqxSwapScreen(
              initialFromSymbol: 'DOT',
              initialToSymbol: 'DOT',
              initialAmount: '10',
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('swap-same-token-error')), findsOneWidget);
      expect(find.text('Blocked: Same-Token Pair'), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets(
        'Portfolio & PnL Analytics renders 1D-ALL timeframes, equity curve, Net PnL, Allocation bar, Best/Worst cards, and Spot/LP/Timelock sub-tabs',
        (tester) async {
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.binding.setSurfaceSize(const Size(600, 1100));

      await tester.pumpWidget(
        const MaterialApp(
          home: PortfolioAnalyticsScreen(showAppBar: true),
        ),
      );
      await tester.pumpAndSettle();

      for (final tf in const ['1D', '7D', '30D', '90D', 'ALL']) {
        expect(find.byKey(ValueKey('portfolio-timeframe-$tf')), findsOneWidget);
      }
      expect(find.byKey(const ValueKey('portfolio-equity-card')), findsOneWidget);
      expect(find.byKey(const ValueKey('portfolio-net-pnl-badge')), findsOneWidget);
      expect(
        find.byKey(const ValueKey('portfolio-allocation-card')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('portfolio-best-performer')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('portfolio-worst-performer')),
        findsOneWidget,
      );

      for (final bucket in const ['Spot', 'LP', 'Timelock']) {
        final tab = find.byKey(ValueKey('portfolio-bucket-$bucket'));
        expect(tab, findsOneWidget);
        await tester.ensureVisible(tab);
        await tester.pumpAndSettle();
        await tester.tap(tab);
        await tester.pump();
      }
      expect(tester.takeException(), isNull);
    });
  });
}
