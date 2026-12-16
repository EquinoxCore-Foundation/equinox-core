import 'dart:convert';

import 'package:equinox_super_wallet/eqx_clean_wallet_tab.dart';
import 'package:equinox_super_wallet/eqx_easy_pay_sheet.dart';
import 'package:equinox_super_wallet/eqx_swap_screen.dart';
import 'package:equinox_super_wallet/main.dart';
import 'package:equinox_super_wallet/services/equinox_dex_service.dart';
import 'package:equinox_super_wallet/services/equinox_intent_service.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:equinox_super_wallet/services/theme_controller.dart';
import 'package:equinox_super_wallet/widgets/swap/atomic_fee_split_bar.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

MockClient _createSwapMockClient({
  int lpAtomic = 150000,
  int builderAtomic = 100000,
  int founderAtomic = 50000,
  int effectiveFeeBps = 30,
}) {
  return MockClient((req) async {
    final decoded = jsonDecode(req.body) as Map<String, dynamic>;
    final method = decoded['method'] as String;
    final params = decoded['params'] is Map
        ? Map<String, dynamic>.from(decoded['params'] as Map)
        : <String, dynamic>{};

    Map<String, dynamic> result;
    switch (method) {
      case 'eqx_listPools':
        result = {
          'chain_id': 9333,
          'network': 'testnet',
          'count': 1,
          'pools': [
            {
              'pool_id': 'EQX_USDT',
              'token_a': 'EQX',
              'token_b': 'USDT',
              'reserve_a_atomic': '10000000000000',
              'reserve_b_atomic': '5000000000000',
              'spot_price_fp8': '50000000',
              'total_lp_shares': '7071067811865',
              'fee_tier': {
                'tier_name': 'standard',
                'mode': 'dynamic',
                'dynamic_enabled': true,
                'base_fee_bps': effectiveFeeBps,
                'min_fee_bps': 3,
                'max_fee_bps': 90,
                'effective_fee_bps': effectiveFeeBps,
                'volatility_ema_bps': 0,
              },
            },
          ],
        };
        break;
      case 'eqx_getFeeTiers':
        result = {
          'chain_id': 9333,
          'network': 'testnet',
          'supported_tiers': [
            {'name': 'stable', 'fee_bps': 3, 'description': 'Stable'},
            {'name': 'standard', 'fee_bps': 30, 'description': 'Standard'},
            {'name': 'high_volatility', 'fee_bps': 90, 'description': 'Volatile'},
          ],
          'proportional_split': {
            'lp_reserve_bps': 5000,
            'builder_bps': 3333,
            'founder_treasury_bps': 1667,
            'bps_denominator': 10000,
          },
          'anti_whale_max_drain_bps': 500,
          'mempool_pending_txns': 0,
          'pools': const [],
        };
        break;
      case 'eqx_listSwapHooks':
        result = {
          'chain_id': 9333,
          'network': 'testnet',
          'count': 0,
          'hooks': const [],
        };
        break;
      case 'eqx_getSwapHookLogs':
        result = {
          'chain_id': 9333,
          'network': 'testnet',
          'count': 0,
          'logs': const [],
        };
        break;
      case 'eqx_getSwapQuote':
      case 'eqx_getDexQuote':
        final amountIn = params['amount_in_atomic']?.toString() ?? '100000000';
        final inputToken = params['input_token']?.toString() ?? 'USDT';
        final outToken = inputToken == 'EQX' ? 'USDT' : 'EQX';
        result = {
          'pool_id': 'EQX_USDT',
          'input_token': inputToken,
          'output_token': outToken,
          'amount_in_atomic': amountIn,
          'net_input_atomic': amountIn,
          'estimated_output_atomic': '1950000000',
          'total_fee_atomic':
              (lpAtomic + builderAtomic + founderAtomic).toString(),
          'lp_fee_atomic': lpAtomic.toString(),
          'builder_fee_atomic': builderAtomic.toString(),
          'founder_fee_atomic': founderAtomic.toString(),
          'rebate_atomic': '0',
          'effective_fee_bps': params['fee_tier_bps'] ?? effectiveFeeBps,
          'fee_tier': 'standard',
          'hook_id': params['hook_id'] ?? 'standard',
          'allowed': true,
          'auto_dca': false,
          'price_impact_pct': 0.12,
          'reserve_drain_bps': 10,
          'emitted_events': const ['QuoteSimulated'],
        };
        break;
      default:
        result = const {};
    }

    return http.Response(
      jsonEncode({
        'jsonrpc': '2.0',
        'id': decoded['id'],
        'result': result,
      }),
      200,
      headers: const {'content-type': 'application/json'},
    );
  });
}

void main() {
  setUp(() {
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );
    EquinoxIntentController.instance.resetForTest();
    EquinoxDeepLinkController.instance.resetForTest();
  });

  tearDown(() {
    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: true,
    );
  });

  test('EquinoxIntentParser parses AI Swap and Send commands accurately', () {
    final swapIntent = EquinoxIntentParser.parseCommand(
      'swap 10 tUSDT to tEQX',
    );
    expect(swapIntent.kind, EquinoxIntentKind.swap);
    expect(swapIntent.source, EquinoxIntentSource.aiCommandBar);
    expect(swapIntent.amount, 10.0);
    expect(swapIntent.amountText, '10');
    expect(swapIntent.fromToken, 'tUSDT');
    expect(swapIntent.toToken, 'tEQX');

    final sendIntent = EquinoxIntentParser.parseCommand(
      'send 5 tEQX to teqx1abc1234567890',
    );
    expect(sendIntent.kind, EquinoxIntentKind.send);
    expect(sendIntent.source, EquinoxIntentSource.aiCommandBar);
    expect(sendIntent.amount, 5.0);
    expect(sendIntent.amountText, '5');
    expect(sendIntent.asset, 'tEQX');
    expect(sendIntent.recipient, 'teqx1abc1234567890');

    final sendWithMemo = EquinoxIntentParser.parseCommand(
      'pay 2.5 usdt to @builder.eqx memo Espresso',
    );
    expect(sendWithMemo.kind, EquinoxIntentKind.send);
    expect(sendWithMemo.asset, 'USDT');
    expect(sendWithMemo.amountText, '2.5');
    expect(sendWithMemo.recipient, '@builder.eqx');
    expect(sendWithMemo.memo, 'Espresso');
  });

  test('EquinoxDeepLinkParser parses equinox://swap and equinox://pay URIs',
      () {
    final swapLink = EquinoxDeepLinkParser.parse(
      'equinox://swap?from=tUSDT&to=tEQX&amount=10&fee_tier_bps=3&hook_id=anti_whale_2pct&chain=9333',
    );
    expect(swapLink.kind, EquinoxIntentKind.swap);
    expect(swapLink.source, EquinoxIntentSource.deepLink);
    expect(swapLink.fromToken, 'tUSDT');
    expect(swapLink.toToken, 'tEQX');
    expect(swapLink.amountText, '10');
    expect(swapLink.feeTierBps, 3);
    expect(swapLink.hookId, 'anti_whale_2pct');

    final payLink = EquinoxDeepLinkParser.parse(
      'equinox://pay?to=teqx1walletconnect99&amount=5&asset=tEQX&memo=Coffee&chain=9333',
    );
    expect(payLink.kind, EquinoxIntentKind.send);
    expect(payLink.source, EquinoxIntentSource.deepLink);
    expect(payLink.recipient, 'teqx1walletconnect99');
    expect(payLink.amountText, '5');
    expect(payLink.asset, 'tEQX');
    expect(payLink.memo, 'Coffee');

    final legacyPayLink = EquinoxDeepLinkParser.parse(
      'equinox:teqx1legacyaddr?amount=3.5&chain=9333',
    );
    expect(legacyPayLink.kind, EquinoxIntentKind.send);
    expect(legacyPayLink.recipient, 'teqx1legacyaddr');
    expect(legacyPayLink.amountText, '3.5');
    expect(legacyPayLink.asset, 'tEQX');

    expect(
      () => EquinoxDeepLinkParser.parse('https://example.com/swap'),
      throwsFormatException,
    );
    expect(
      () => EquinoxDeepLinkParser.parse('equinox://unknown?foo=bar'),
      throwsFormatException,
    );
    expect(
      () => EquinoxDeepLinkParser.parse('equinox://swap?amount=-5'),
      throwsFormatException,
    );
  });

  testWidgets(
      'AI Intent Command Bar populates Send sheet and Swap tab on Dashboard',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(1280, 900));
    addTearDown(() => tester.binding.setSurfaceSize(null));

    final mockClient = _createSwapMockClient();
    final dex = EquinoxDexService(
      EquinoxRpcService(
        networkConfig: NetworkController.instance.config,
        httpClient: mockClient,
      ),
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxCleanWalletTab(
            eqxHttpClient: mockClient,
            swapDexService: dex,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.byKey(const ValueKey('ai-intent-command-bar')),
      findsOneWidget,
    );

    // 1. Test Send Intent -> opens EqxEasyPaySheet with prefilled values
    await tester.enterText(
      find.byKey(const ValueKey('ai-intent-command-input')),
      'send 5 tEQX to teqx1intendedrecipient',
    );
    await tester.pump();
    expect(
      find.byKey(const ValueKey('ai-intent-preview-badge')),
      findsOneWidget,
    );

    await tester.tap(find.byKey(const ValueKey('ai-intent-submit-btn')));
    await tester.pumpAndSettle();

    expect(find.byType(EqxEasyPaySheet), findsOneWidget);
    expect(find.text('Prefilled via AI Intent Command'), findsOneWidget);
    expect(find.text('teqx1intendedrecipient'), findsOneWidget);
    expect(find.text('5'), findsOneWidget);

    Navigator.of(tester.element(find.byType(EqxEasyPaySheet))).pop();
    await tester.pumpAndSettle();

    // 2. Test Swap Intent -> opens Swap sheet prefilled with tUSDT -> tEQX, 10
    await tester.enterText(
      find.byKey(const ValueKey('ai-intent-command-input')),
      'swap 10 tUSDT to tEQX',
    );
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('ai-intent-submit-btn')));
    await tester.pumpAndSettle();

    final swapFinder = find.byType(EqxSwapScreen);
    expect(swapFinder, findsOneWidget);
    expect(
      find.descendant(of: swapFinder, matching: find.text('tUSDT')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: swapFinder, matching: find.text('tEQX')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: swapFinder, matching: find.text('10')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('atomic-fee-split-bar')),
      findsOneWidget,
    );
  });

  testWidgets(
      'Swap confirmation card displays real-time visual Atomic Fee Split Bar',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(1280, 900));
    addTearDown(() => tester.binding.setSurfaceSize(null));

    final mockClient = _createSwapMockClient(
      lpAtomic: 500000,
      builderAtomic: 333300,
      founderAtomic: 166700,
      effectiveFeeBps: 30,
    );
    final dex = EquinoxDexService(
      EquinoxRpcService(
        networkConfig: NetworkController.instance.config,
        httpClient: mockClient,
      ),
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxSwapScreen(
            dexService: dex,
            initialFromSymbol: 'tUSDT',
            initialToSymbol: 'tEQX',
            initialAmount: '10',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.byType(AtomicFeeSplitBar), findsOneWidget);
    expect(
      find.byKey(const ValueKey('atomic-fee-split-bar')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('atomic-split-lp-segment')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('atomic-split-builder-segment')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey('atomic-split-protocol-segment')),
      findsOneWidget,
    );
    expect(find.text('Atomic Fee Split Bar'), findsOneWidget);
    expect(find.text('LP Pool 50.0%'), findsOneWidget);
    expect(find.text('Builder (@builder.eqx) 33.3%'), findsOneWidget);
    expect(find.text('Protocol Treasury 16.7%'), findsOneWidget);
  });

  testWidgets(
      'EquinoxCleanShell activates equinox://swap and equinox://pay deep links',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(1280, 900));
    addTearDown(() => tester.binding.setSurfaceSize(null));

    final palette = ThemeController.paletteFor(ThemeController.currentSkin);
    expect(palette.primary, isNotNull);

    await tester.pumpWidget(
      MaterialApp(
        home: EquinoxCleanShell(
          vaultName: 'Main Vault',
          vaultAddress: 'teqx1testvaultaddress',
          onSignOut: () {},
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 200));

    // Trigger equinox://swap deep link
    await EquinoxDeepLinkController.instance.handleUriString(
      'equinox://swap?from=tUSDT&to=tEQX&amount=25&fee_tier_bps=90',
    );
    await tester.pump(const Duration(milliseconds: 200));

    final swapFinder = find.byType(EqxSwapScreen);
    expect(
      find.descendant(of: swapFinder, matching: find.text('tUSDT')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: swapFinder, matching: find.text('tEQX')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: swapFinder, matching: find.text('25')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: swapFinder, matching: find.text('90 bps')),
      findsOneWidget,
    );

    // Trigger equinox://pay deep link
    await EquinoxDeepLinkController.instance.handleUriString(
      'equinox://pay?to=teqx1merchantpay123&amount=7.5&asset=tEQX&memo=WCOrder',
    );
    await tester.pumpAndSettle();

    expect(find.byType(EqxEasyPaySheet), findsOneWidget);
    expect(find.text('Prefilled via equinox://pay Deep Link'), findsOneWidget);
    expect(find.text('teqx1merchantpay123'), findsOneWidget);
    expect(find.text('7.5'), findsOneWidget);
  });
}
