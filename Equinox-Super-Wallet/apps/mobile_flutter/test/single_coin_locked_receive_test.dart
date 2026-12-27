import 'dart:convert';

import 'package:equinox_super_wallet/eqx_clean_merchant_tab.dart';
import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_multichain_sheet.dart';
import 'package:equinox_super_wallet/eqx_multichain_vault.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:qr_flutter/qr_flutter.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const testMnemonic =
      'abandon abandon abandon abandon abandon abandon abandon abandon '
      'abandon abandon abandon about';

  MockClient buildMockEqxClient() {
    return MockClient((req) async {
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
              'unconfirmed_incoming': '0',
              'unconfirmed_outgoing': '0',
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
  }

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

  test('ReceiveAssetCatalog.resolveCode uniquely resolves all chains and USDT variants', () {
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Equinox Testnet', symbol: 'tEQX'),
      'EQX',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Bitcoin', symbol: 'BTC'),
      'BTC',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'BNB Smart Chain', symbol: 'BNB'),
      'BNB',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Polygon', symbol: 'POL'),
      'POL',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Base', symbol: 'ETH'),
      'BASE',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Arbitrum One', symbol: 'ETH'),
      'ARB',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Optimism', symbol: 'ETH'),
      'OP',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Avalanche C-Chain', symbol: 'AVAX'),
      'AVAX',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Arbitrum One USDT', symbol: 'USDT'),
      'ARB-USDT',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'BNB Smart Chain USDT', symbol: 'USDT'),
      'BSC-USDT',
    );
    expect(
      ReceiveAssetCatalog.resolveCode(chainName: 'Polygon USDT', symbol: 'USDT'),
      'POL-USDT',
    );
  });

  testWidgets(
      'EqxCleanMerchantTab with initialChain stays strictly in Single-Coin Locked mode without switcher chips',
      (tester) async {
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: EqxCleanMerchantTab(initialChain: 'BTC'),
        ),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));

    expect(find.byKey(const ValueKey('receive-locked-badge')), findsOneWidget);
    expect(find.textContaining('SINGLE-COIN LOCKED'), findsOneWidget);
    expect(find.text('Receive BTC'), findsOneWidget);
    expect(find.textContaining('bc1'), findsWidgets);
    expect(find.byKey(const ValueKey('receive-network-warning')), findsOneWidget);
    expect(
      find.textContaining('Only send BTC on Bitcoin Mainnet (Bech32) to this address'),
      findsOneWidget,
    );
    expect(find.byKey(const ValueKey('receive-copy-address-btn')), findsOneWidget);
    expect(find.byType(QrImageView), findsOneWidget);

    // Must NOT expose coin-switching chips or unlock button when opened for a specific coin.
    expect(find.byType(ChoiceChip), findsNothing);
    expect(find.byKey(const ValueKey('receive-change-coin-btn')), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'Dashboard asset tap opens Single-Coin Locked Receive QR for BTC and TON without other coin chips',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(480, 960));

    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxCleanWalletTab(
            eqxHttpClient: buildMockEqxClient(),
            initialUsdPrices: const {'BTC': 97000.0, 'TON': 6.5},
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
        .byWidgetPredicate(
          (w) => w is Scrollable && w.axisDirection == AxisDirection.down,
        )
        .first;

    // 1. Filter to Bitcoin and tap BTC QR icon from dashboard -> opens locked BTC Receive view only
    final btcFilter = find.byKey(const ValueKey('dashboard-chain-filter-Bitcoin'));
    await tester.scrollUntilVisible(
      btcFilter,
      200,
      scrollable: mobileScrollable,
    );
    await tester.ensureVisible(btcFilter);
    await tester.pumpAndSettle();
    await tester.tap(btcFilter);
    await tester.pumpAndSettle();

    final btcQrBtn = find.byKey(const ValueKey('receive-qr-Bitcoin'));
    await tester.scrollUntilVisible(
      btcQrBtn,
      200,
      scrollable: mobileScrollable,
    );
    await tester.ensureVisible(btcQrBtn);
    await tester.pumpAndSettle();
    await tester.tap(btcQrBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('Receive BTC'), findsOneWidget);
    expect(find.textContaining('bc1'), findsWidgets);
    expect(
      find.textContaining('Only send BTC on Bitcoin Mainnet (Bech32) to this address'),
      findsOneWidget,
    );
    // Inside the modal sheet, zero coin-switcher ChoiceChips exist
    final modalSheet = find.byType(EqxCleanMerchantTab);
    expect(modalSheet, findsOneWidget);
    expect(
      find.descendant(of: modalSheet, matching: find.byType(ChoiceChip)),
      findsNothing,
    );
    expect(
      find.descendant(of: modalSheet, matching: find.text('TON')),
      findsNothing,
    );
    expect(
      find.descendant(of: modalSheet, matching: find.text('SOL')),
      findsNothing,
    );

    // Dismiss BTC sheet
    Navigator.of(tester.element(modalSheet)).pop();
    await tester.pumpAndSettle();

    // 2. Filter to TON and tap TON QR icon -> opens locked TON Receive view only
    final tonFilter = find.byKey(const ValueKey('dashboard-chain-filter-TON'));
    if (tonFilter.evaluate().isEmpty) {
      await tester.scrollUntilVisible(
        tonFilter,
        -200,
        scrollable: mobileScrollable,
      );
    }
    if (tonFilter.evaluate().isNotEmpty) {
      await tester.ensureVisible(tonFilter);
      await tester.pumpAndSettle();
      final chipScrollable = find.descendant(
        of: find.byKey(const ValueKey('dashboard-chain-filter-scroll')),
        matching: find.byType(Scrollable),
      );
      if (chipScrollable.evaluate().isNotEmpty) {
        for (var i = 0; i < 8; i++) {
          final box = tester.renderObject<RenderBox>(tonFilter);
          final pos = box.localToGlobal(Offset.zero);
          if (pos.dx >= 16 && pos.dx + box.size.width <= 464) break;
          await tester.drag(
            chipScrollable,
            Offset(pos.dx < 16 ? 140 : -140, 0),
          );
          await tester.pumpAndSettle();
        }
      }
      await tester.tap(tonFilter);
      await tester.pumpAndSettle();
    } else {
      final allChip = find
          .descendant(
            of: find.byKey(const ValueKey('dashboard-chain-filter-scroll')),
            matching: find.byType(ChoiceChip),
          )
          .first;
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
    await tester.tap(tonQrBtn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('Receive TON'), findsOneWidget);
    expect(find.textContaining('UQ'), findsWidgets);
    expect(
      find.textContaining('Only send TON on The Open Network (TON) to this address'),
      findsOneWidget,
    );
    final tonModal = find.byType(EqxCleanMerchantTab);
    expect(
      find.descendant(of: tonModal, matching: find.byType(ChoiceChip)),
      findsNothing,
    );
    expect(
      find.descendant(of: tonModal, matching: find.text('BTC')),
      findsNothing,
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'Generic Receive picker shows Select Asset to Receive before locking single-coin QR',
      (tester) async {
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: EqxCleanMerchantTab(),
        ),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));

    // Step 1: Picker is shown; no QR yet.
    expect(find.text('Select Asset to Receive'), findsOneWidget);
    expect(find.byType(QrImageView), findsNothing);

    final arbUsdtRow = find.byKey(const ValueKey('receive-select-ARB-USDT'));
    await tester.ensureVisible(arbUsdtRow);
    await tester.pumpAndSettle();
    await tester.tap(arbUsdtRow);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));

    // Step 2: Locked to Arbitrum One USDT with zero ChoiceChips.
    expect(find.byKey(const ValueKey('receive-locked-badge')), findsOneWidget);
    expect(find.textContaining('ARBITRUM ONE USDT'), findsOneWidget);
    expect(find.textContaining('Chain 42161'), findsWidgets);
    expect(find.byType(QrImageView), findsOneWidget);
    expect(find.byType(ChoiceChip), findsNothing);
    expect(find.byKey(const ValueKey('receive-change-coin-btn')), findsOneWidget);

    // Deliberately change back to picker.
    final changeBtn = find.byKey(const ValueKey('receive-change-coin-btn'));
    await tester.ensureVisible(changeBtn);
    await tester.pumpAndSettle();
    await tester.tap(changeBtn);
    await tester.pump();
    expect(find.text('Select Asset to Receive'), findsOneWidget);
    expect(find.byType(QrImageView), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'EqxMultiChainSheet removes unguarded inline Copy Address and opens Single-Coin Locked QR on row tap',
      (tester) async {
    EqxMultiChainVault.unlockEphemeralSession(testMnemonic);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: EqxMultiChainSheet(),
        ),
      ),
    );
    await tester.pump();
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 300)),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));

    expect(
      find.text('Hardware Encrypted BIP-39 • Single-Coin Locked Receive'),
      findsOneWidget,
    );
    expect(find.text('Copy Address'), findsNothing);

    final btcRow = find.byKey(const ValueKey('multichain-row-BTC-Bitcoin'));
    await tester.ensureVisible(btcRow);
    await tester.pumpAndSettle();
    await tester.tap(btcRow);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.byKey(const ValueKey('receive-locked-badge')), findsOneWidget);
    expect(find.text('Receive BTC'), findsOneWidget);
    expect(find.byType(QrImageView), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
