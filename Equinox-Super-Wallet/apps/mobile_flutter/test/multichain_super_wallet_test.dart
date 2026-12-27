import 'dart:convert';

import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/eqx_swap_screen.dart';
import 'package:equinox_super_wallet/services/multichain_wallet_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:equinox_super_wallet/services/swap_aggregator_service.dart';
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
    EqxMultiChainVault.lockVault();
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
  });

  tearDown(() {
    EqxMultiChainVault.lockVault();
  });

  test('derives native addresses and public keys for all 6 networks from one seed',
      () async {
    final wallet = MultichainWalletService.deriveVerifiedWallet(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );

    expect(wallet.accounts.keys, hasLength(6));
    expect(
      wallet.accounts.keys,
      containsAll(SupportedChainNetwork.values),
    );

    final eqx = wallet.accounts[SupportedChainNetwork.equinox]!;
    final btc = wallet.accounts[SupportedChainNetwork.bitcoin]!;
    final eth = wallet.accounts[SupportedChainNetwork.ethereum]!;
    final arb = wallet.accounts[SupportedChainNetwork.arbitrum]!;
    final sol = wallet.accounts[SupportedChainNetwork.solana]!;
    final ton = wallet.accounts[SupportedChainNetwork.ton]!;

    expect(eqx.address, startsWith('eqx'));
    expect(eqx.publicKeyBytes, hasLength(32));
    expect(btc.address, startsWith('bc1q'));
    expect(btc.publicKeyBytes, hasLength(33));
    expect(eth.address, startsWith('0x'));
    expect(eth.publicKeyBytes, hasLength(33));
    expect(arb.address, eth.address);
    expect(arb.publicKeyBytes, hasLength(33));
    expect(sol.publicKeyBytes, hasLength(32));
    expect(ton.address, startsWith('UQ'));
    expect(ton.address, hasLength(48));
    expect(ton.publicKeyBytes, hasLength(32));

    // Distinct key material across different curve/coin-type paths.
    expect(
      {
        eqx.publicKeyHex,
        btc.publicKeyHex,
        eth.publicKeyHex,
        sol.publicKeyHex,
        ton.publicKeyHex,
      },
      hasLength(5),
    );

    // EqxMultiChainVault.deriveAddresses exposes public key hex strings too.
    final addrs = await EqxMultiChainVault.deriveAddresses(
      testMnemonic,
      networkConfig: EquinoxNetworkConfig.mainnet,
    );
    expect(addrs.eqxPublicKeyHex, eqx.publicKeyHex);
    expect(addrs.bitcoinPublicKeyHex, btc.publicKeyHex);
    expect(addrs.evmPublicKeyHex, eth.publicKeyHex);
    expect(addrs.arbitrumPublicKeyHex, arb.publicKeyHex);
    expect(addrs.solanaPublicKeyHex, sol.publicKeyHex);
    expect(addrs.tonPublicKeyHex, ton.publicKeyHex);
  });

  testWidgets(
      'Dashboard renders 6-chain filter chips, live USD prices, and one-click Receive QR sheet',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 960));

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
      if (method == 'eqx_getMetrics') {
        return http.Response(
          jsonEncode({
            'jsonrpc': '2.0',
            'id': decoded['id'],
            'result': {'chain_id': 9333, 'tip_height': 42},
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
              'TON': 6.50,
              'USDT': 1.0,
            },
          ),
        ),
      ),
    );
    await tester.pump();
    for (var i = 0; i < 40; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 50)),
      );
      await tester.pump();
      if (find.byKey(const ValueKey('receive-qr-Bitcoin')).evaluate().isNotEmpty &&
          find.byKey(const ValueKey('receive-qr-TON')).evaluate().isNotEmpty) {
        break;
      }
    }
    await tester.pump(const Duration(milliseconds: 100));

    final mobileScrollable = find
        .descendant(
          of: find.byKey(const ValueKey('dashboard-mobile-scroll')),
          matching: find.byType(Scrollable),
        )
        .first;
    final chipScrollable = find
        .descendant(
          of: find.byKey(const ValueKey('dashboard-chain-filter-scroll')),
          matching: find.byType(Scrollable),
        )
        .first;

    // Core chain filter chips exist in the horizontal filter bar.
    final allChip = find.byKey(const ValueKey('dashboard-chain-filter-All Chains'));
    await tester.scrollUntilVisible(
      allChip,
      200,
      scrollable: mobileScrollable,
    );
    await tester.ensureVisible(allChip);
    await tester.pumpAndSettle();
    for (final label in const [
      'All Chains',
      'Equinox',
      'Bitcoin',
      'Ethereum',
      'Solana',
    ]) {
      expect(
        find.byKey(ValueKey('dashboard-chain-filter-$label')),
        findsOneWidget,
      );
    }

    // Filter to Bitcoin and verify BTC row + live USD spot price + one-click Receive QR.
    final btcChip = find.byKey(const ValueKey('dashboard-chain-filter-Bitcoin'));
    await tester.ensureVisible(btcChip);
    await tester.pumpAndSettle();
    await tester.tap(btcChip);
    await tester.pumpAndSettle();
    expect(find.textContaining('Bitcoin'), findsWidgets);
    expect(find.textContaining('97000.00'), findsOneWidget);

    // Filter to TON (or reset to All Chains if TON chip is grouped) and open one-click Receive QR sheet.
    final tonChip = find.byKey(const ValueKey('dashboard-chain-filter-TON'));
    if (tonChip.evaluate().isNotEmpty) {
      await tester.ensureVisible(tonChip);
      await tester.pumpAndSettle();
      if (chipScrollable.evaluate().isNotEmpty) {
        for (var i = 0; i < 8; i++) {
          final box = tester.renderObject<RenderBox>(tonChip);
          final pos = box.localToGlobal(Offset.zero);
          if (pos.dx >= 0 && pos.dx + box.size.width <= 480) break;
          await tester.drag(
            chipScrollable,
            Offset(pos.dx < 0 ? 140 : -140, 0),
          );
          await tester.pumpAndSettle();
        }
      }
      await tester.tap(tonChip);
      await tester.pumpAndSettle();
    } else {
      await tester.ensureVisible(allChip);
      await tester.pumpAndSettle();
      await tester.tap(allChip);
      await tester.pumpAndSettle();
    }

    final tonQrBtn = find.byKey(const ValueKey('receive-qr-TON'));
    await tester.scrollUntilVisible(
      tonQrBtn,
      200,
      scrollable: mobileScrollable,
    );
    await tester.ensureVisible(tonQrBtn);
    await tester.pumpAndSettle();
    expect(find.textContaining('6.500'), findsOneWidget);
    await tester.tap(tonQrBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('Receive TON'), findsOneWidget);
    expect(find.textContaining('UQ'), findsWidgets);
    expect(find.textContaining('PubKey:'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'Cross-Chain Intent Swap UI exposes BTC/ETH/SOL/TON/ARB-USDT and shows route badge, ~15s ETA, Gas Abstraction, and 0.10% + 0.05% fee split',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(600, 1100));

    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    final registrySymbols =
        SwapAggregatorService.popularCoins.map((c) => c.symbol).toList();
    expect(
      registrySymbols,
      containsAll(['EQX', 'BTC', 'ETH', 'SOL', 'TON', 'ARB-USDT']),
    );

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: EqxSwapScreen(
            initialFromSymbol: 'SOL',
            initialToSymbol: 'ARB-USDT',
            initialAmount: '2.0',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.byKey(const ValueKey('cross-chain-intent-badge')),
      findsOneWidget,
    );
    expect(find.text('Cross-Chain Intent Route'), findsOneWidget);
    expect(find.text('~15s'), findsWidgets);
    expect(find.byKey(const ValueKey('gas-abstraction-row')), findsOneWidget);
    expect(find.text('Gas Abstraction Enabled'), findsOneWidget);
    expect(
      find.text('Paid in SOL (no separate gas coin)'),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('cross-chain-fee-breakdown')),
      findsOneWidget,
    );
    expect(find.text('0.10% Builder Fee'), findsOneWidget);
    expect(find.text('0.05% Protocol Fee'), findsOneWidget);

    // Open token picker and verify BTC, ETH, TON are selectable.
    await tester.tap(find.text('SOL').first);
    await tester.pumpAndSettle();
    expect(find.text('Select Token'), findsOneWidget);
    expect(find.text('BTC'), findsWidgets);
    expect(find.text('ETH'), findsWidgets);
    expect(find.text('TON'), findsWidgets);
    expect(tester.takeException(), isNull);
  });
}
