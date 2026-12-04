import 'package:equinox_super_wallet/widgets/buy_crypto_sheet.dart';
import 'package:equinox_super_wallet/widgets/spend_gift_cards_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('cashout tab clearly indicates checkout is unavailable',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 800));
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: BuyCryptoSheet(
            walletAddress: '0x1111111111111111111111111111111111111111',
          ),
        ),
      ),
    );

    await tester.tap(find.text('Safe Cashout'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining(
        'Provider checkout is unavailable in this build. No purchase, '
        'deposit, or cashout can be submitted here.',
      ),
      findsOneWidget,
    );
    expect(find.text('Onmeta Off-Ramp'), findsOneWidget);
    expect(find.text('Onramp.money'), findsOneWidget);
    expect(find.text('Checkout unavailable'), findsWidgets);
    expect(find.text('Provider checkout unavailable'), findsOneWidget);
    expect(find.text('Cash out POL to Bank'), findsNothing);
  });

  testWidgets('gift card sheet lists Indian and global brands', (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(400, 900));
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: SpendGiftCardsSheet(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Amazon'), findsOneWidget);
    expect(find.text('Flipkart'), findsOneWidget);
    expect(find.text('Swiggy'), findsOneWidget);
    expect(find.text('Zomato'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('Mobile Recharge'),
      300,
      scrollable: find.byType(Scrollable).last,
    );
    expect(find.text('Mobile Recharge'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
