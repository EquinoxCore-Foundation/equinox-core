import 'package:equinox_super_wallet/eqx_easy_pay_sheet.dart';
import 'package:equinox_super_wallet/eqx_i18n.dart';
import 'package:equinox_super_wallet/eqx_swap_screen.dart';
import 'package:equinox_super_wallet/screens/auto_earn_screen.dart';
import 'package:equinox_super_wallet/services/swap_aggregator_service.dart';
import 'package:equinox_super_wallet/widgets/buy_crypto_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('EQX reference-rate quote is preview-only', () async {
    final quote = await SwapAggregatorService.getQuote(
      fromSymbol: 'EQX',
      toSymbol: 'ETH',
      amount: 1,
    );

    expect(quote.provider, SwapProvider.preview);
    expect(quote.isLive, isFalse);
    expect(quote.routeDescription, contains('not a live DEX quote'));
  });

  testWidgets('Send stays a preview and reports no payment', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 900));
    EqxI18n.setLanguage('en');
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: EqxEasyPaySheet()),
      ),
    );

    expect(find.textContaining('Fee estimate unavailable'), findsOneWidget);
    await tester.enterText(
      find.byType(TextField).first,
      '0x1111111111111111111111111111111111111111',
    );
    await tester.tap(find.text('Send unavailable — preview only'));
    await tester.pump();

    expect(find.textContaining('No payment or transaction was submitted.'),
        findsOneWidget);
    expect(find.byType(AlertDialog), findsNothing);
  });

  testWidgets('Swap screen cannot submit a preview quote', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(600, 1000));
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: EqxSwapScreen()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.textContaining('cannot submit a swap'), findsOneWidget);
    final button = tester.widget<ElevatedButton>(
      find.ancestor(
        of: find.text('Swap unavailable — preview only'),
        matching: find.byType(ElevatedButton),
      ),
    );
    expect(button.onPressed, isNull);
  });

  testWidgets('Auto-Earn is labeled as a simulation', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 900));
    await tester.pumpWidget(
      const MaterialApp(home: AutoEarnScreen()),
    );

    expect(find.textContaining('not a live rate or offer'), findsOneWidget);
    expect(find.text('Simulate deposit'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text(
          'Simulation only — no wallet funds move and no transaction is sent.'),
      250,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Simulation only — no wallet funds move and no transaction is sent.'),
        findsOneWidget);
  });

  testWidgets('Buy crypto provider checkout is unavailable', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 900));
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: BuyCryptoSheet(walletAddress: '')),
      ),
    );

    expect(find.textContaining('Provider checkout is unavailable'), findsOneWidget);
    final button = tester.widget<ElevatedButton>(
      find.ancestor(
        of: find.text('Provider checkout unavailable'),
        matching: find.byType(ElevatedButton),
      ),
    );
    expect(button.onPressed, isNull);
  });
}
