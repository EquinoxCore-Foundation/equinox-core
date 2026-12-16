import 'dart:convert';

import 'package:equinox_super_wallet/eqx_swap_screen.dart';
import 'package:equinox_super_wallet/services/equinox_dex_service.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

class _MockDexBackend {
  final List<String> methodsCalled = [];
  final List<Map<String, dynamic>> paramsCalled = [];

  int feeBps = 30;
  String tierName = 'standard';
  bool dynamicEnabled = true;
  BigInt reserveA = BigInt.from(100000) * BigInt.from(100000000);
  BigInt reserveB = BigInt.from(50000) * BigInt.from(100000000);
  BigInt totalShares = BigInt.from(7071067811865);
  BigInt providerShares = BigInt.from(250000000000);
  BigInt walletBalanceAtomic = BigInt.from(5000) * BigInt.from(100000000);

  final List<Map<String, dynamic>> hooks = [
    {
      'hook_id': 'hook_a1b2c3d4e5f60708',
      'name': 'Slippage Guard 2%',
      'pool_id': 'EQX_USDT',
      'owner': 'teqx1testowner000000000000000000',
      'phase': 'before_swap',
      'priority': 10,
      'enabled': true,
      'rules': [
        {'type': 'max_slippage_bps', 'max_bps': 200},
      ],
      'execution_count': 3,
      'revert_count': 0,
      'last_executed_height': 40,
      'created_height': 12,
    },
  ];

  MockClient createClient() {
    return MockClient((req) async {
      final decoded = jsonDecode(req.body) as Map<String, dynamic>;
      final method = decoded['method'] as String;
      final rawParams = decoded['params'];
      final params = rawParams is Map
          ? Map<String, dynamic>.from(rawParams)
          : <String, dynamic>{};
      methodsCalled.add(method);
      paramsCalled.add(params);

      return http.Response(
        jsonEncode({
          'jsonrpc': '2.0',
          'id': decoded['id'],
          'result': _handle(method, params),
        }),
        200,
        headers: const {'content-type': 'application/json'},
      );
    });
  }

  Map<String, dynamic> _poolJson() => {
        'pool_id': 'EQX_USDT',
        'token_a': 'EQX',
        'token_b': 'USDT',
        'reserve_a_atomic': reserveA.toString(),
        'reserve_b_atomic': reserveB.toString(),
        'spot_price_fp8': '50000000',
        'total_lp_shares': totalShares.toString(),
        'provider_lp_shares_atomic': providerShares.toString(),
        'provider_lock_until_height': 0,
        'provider_lp_locked': false,
        'fee_tier': {
          'tier_name': tierName,
          'mode': dynamicEnabled ? 'dynamic' : 'static',
          'dynamic_enabled': dynamicEnabled,
          'base_fee_bps': feeBps,
          'min_fee_bps': 3,
          'max_fee_bps': 90,
          'effective_fee_bps': feeBps,
          'volatility_ema_bps': 4,
        },
        'accrued_fees': {
          'lp_fees_a_atomic': '15000000',
          'lp_fees_b_atomic': '0',
        },
        'cumulative_volume_a_atomic': '100000000000',
        'cumulative_volume_b_atomic': '50000000000',
        'swap_count': 4,
        'auto_dca_count': 1,
      };

  Map<String, dynamic> _handle(String method, Map<String, dynamic> params) {
    switch (method) {
      case 'eqx_getBalance':
        return {
          'balance_atomic': walletBalanceAtomic.toString(),
          'spendable_atomic': walletBalanceAtomic.toString(),
          'balance_eqx': (walletBalanceAtomic.toDouble() / 100000000).toStringAsFixed(8),
        };
      case 'eqx_listPools':
        return {
          'chain_id': 9333,
          'network': 'testnet',
          'count': 1,
          'pools': [_poolJson()],
        };
      case 'eqx_getPoolInfo':
        return _poolJson();
      case 'eqx_getFeeTiers':
        return {
          'chain_id': 9333,
          'network': 'testnet',
          'supported_tiers': [
            {
              'name': 'stable',
              'fee_bps': 3,
              'description': '0.03% — Stable Pairs',
            },
            {
              'name': 'standard',
              'fee_bps': 30,
              'description': '0.30% — Standard Pairs (Default)',
            },
            {
              'name': 'high_volatility',
              'fee_bps': 90,
              'description': '0.90% — High Volatility / New Launches',
            },
          ],
          'proportional_split': {
            'lp_reserve_bps': 5000,
            'builder_bps': 3333,
            'founder_treasury_bps': 1667,
            'bps_denominator': 10000,
          },
          'anti_whale_max_drain_bps': 500,
          'mempool_pending_txns': 2,
          'pools': [
            {
              'pool_id': 'EQX_USDT',
              'pair': 'EQX/USDT',
              'fee_tier': _poolJson()['fee_tier'],
            },
          ],
        };
      case 'eqx_setPoolFeeTier':
        tierName = params['tier']?.toString() ?? 'standard';
        feeBps = tierName == 'stable'
            ? 3
            : (tierName == 'high_volatility' ? 90 : 30);
        dynamicEnabled = params['dynamic_enabled'] != false;
        return {'ok': true, 'pool': _poolJson()};
      case 'eqx_listSwapHooks':
        return {
          'chain_id': 9333,
          'built_in_hooks': [
            'standard',
            'anti_whale_2pct',
            'auto_dca',
            '@<handle>.eqx',
          ],
          'count': hooks.length,
          'hooks': hooks,
        };
      case 'eqx_registerSwapHook':
        final created = {
          'hook_id': params['hook_id']?.toString() ?? 'hook_custom123456',
          'name': params['name']?.toString() ?? 'Custom Hook',
          'pool_id': params['pool_id']?.toString() ?? 'EQX_USDT',
          'owner': params['owner']?.toString() ?? 'teqx1test',
          'phase': params['phase']?.toString() ?? 'before_swap',
          'priority': params['priority'] ?? 10,
          'enabled': true,
          'rules': params['rules'] ?? [],
          'execution_count': 0,
          'revert_count': 0,
          'last_executed_height': 0,
          'created_height': 42,
        };
        hooks.add(created);
        return {'ok': true, 'hook': created};
      case 'eqx_setSwapHookEnabled':
        final hid = params['hook_id']?.toString();
        final en = params['enabled'] == true;
        final found = hooks.firstWhere((h) => h['hook_id'] == hid);
        found['enabled'] = en;
        return {'ok': true, 'hook': found};
      case 'eqx_removeSwapHook':
        final hid = params['hook_id']?.toString();
        hooks.removeWhere((h) => h['hook_id'] == hid);
        return {'ok': true, 'removed_hook_id': hid};
      case 'eqx_getSwapHookLogs':
        return {
          'chain_id': 9333,
          'count': 1,
          'logs': [
            {
              'hook_id': 'hook_a1b2c3d4e5f60708',
              'pool_id': 'EQX_USDT',
              'phase': 'before_swap',
              'trader': 'teqx1trader',
              'allowed': true,
              'effective_fee_bps': feeBps,
              'rebate_atomic': '0',
              'events': ['before_swap:ok'],
              'revert_reason': null,
              'block_height': 41,
              'timestamp': 1700000000,
            },
          ],
        };
      case 'eqx_addLiquidity':
        final addA = BigInt.parse(params['amount_a_atomic'].toString());
        final addB = BigInt.parse(params['amount_b_atomic'].toString());
        reserveA += addA;
        reserveB += addB;
        if (walletBalanceAtomic >= addA) {
          walletBalanceAtomic -= addA;
        }
        const minted = 500000000;
        totalShares += BigInt.from(minted);
        providerShares += BigInt.from(minted);
        return {
          'ok': true,
          'pool_id': 'EQX_USDT',
          'provider': params['provider'],
          'minted_lp_shares': '$minted',
          'reserve_a_atomic': reserveA.toString(),
          'reserve_b_atomic': reserveB.toString(),
          'total_lp_shares': totalShares.toString(),
        };
      case 'eqx_removeLiquidity':
        final burn = BigInt.parse(params['lp_shares_atomic'].toString());
        providerShares -= burn;
        totalShares -= burn;
        return {
          'ok': true,
          'pool_id': 'EQX_USDT',
          'provider': params['provider'],
          'withdrawn_a_atomic': '1000000000',
          'withdrawn_b_atomic': '500000000',
          'reserve_a_atomic': reserveA.toString(),
          'reserve_b_atomic': reserveB.toString(),
        };
      case 'eqx_getSwapQuote':
      case 'eqx_getDexQuote':
      case 'eqx_executeSwap':
        final reqFee = (params['fee_tier_bps'] as num?)?.toInt() ?? feeBps;
        return {
          'ok': true,
          'status': 'SWAP_EXECUTED',
          'pool_id': 'EQX_USDT',
          'hook_id': params['hook_id'] ?? 'standard',
          'auto_dca': params['hook_id'] == 'auto_dca',
          'auto_dca_count': 2,
          'input_token': params['input_token'] ?? 'EQX',
          'output_token':
              (params['input_token'] == 'EQX') ? 'USDT' : 'EQX',
          'allowed': true,
          'revert_reason': null,
          'base_dynamic_fee_bps': reqFee,
          'effective_fee_bps': reqFee,
          'amount_in_atomic': params['amount_in_atomic'] ?? '100000000',
          'estimated_output_atomic': '49800000',
          'amount_out_atomic': '49800000',
          'total_fee_atomic': '300000',
          'fee_split': {
            'lp_fee_atomic': '150000',
            'builder_fee_atomic': '99990',
            'founder_fee_atomic': '50010',
          },
          'rebate_atomic': '0',
          'price_impact_bps': 5,
          'reserve_drain_bps': 1,
          'triggered_hooks': [params['hook_id'] ?? 'standard'],
          'emitted_events': ['hook:ok'],
          'new_reserve_a_atomic': reserveA.toString(),
          'new_reserve_b_atomic': reserveB.toString(),
          'volatility_ema_bps': 4,
        };
      default:
        return {'ok': true};
    }
  }
}

void main() {
  test('EquinoxRpcService sends fee_tier_bps & hook_id on eqx_getSwapQuote/eqx_executeSwap and supports liquidity RPCs',
      () async {
    final backend = _MockDexBackend();
    final rpc = EquinoxRpcService(
      networkConfig: EquinoxNetworkConfig.testnet,
      httpClient: backend.createClient(),
    );

    final quoteRes = await rpc.getSwapQuote(
      poolId: 'EQX_USDT',
      inputToken: 'EQX',
      amountInAtomic: BigInt.from(100000000),
      feeTierBps: 3,
      hookId: 'anti_whale_2pct',
      trader: 'teqx1trader0000000000000000000',
    );
    expect(quoteRes['effective_fee_bps'], 3);
    expect(backend.methodsCalled.last, 'eqx_getSwapQuote');
    expect(backend.paramsCalled.last['fee_tier_bps'], 3);
    expect(backend.paramsCalled.last['hook_id'], 'anti_whale_2pct');

    final execRes = await rpc.executeSwap(
      poolId: 'EQX_USDT',
      inputToken: 'EQX',
      amountInAtomic: BigInt.from(100000000),
      minOutputAtomic: BigInt.from(1),
      feeTierBps: 90,
      hookId: 'auto_dca',
    );
    expect(execRes['status'], 'SWAP_EXECUTED');
    expect(backend.methodsCalled.last, 'eqx_executeSwap');
    expect(backend.paramsCalled.last['fee_tier_bps'], 90);
    expect(backend.paramsCalled.last['hook_id'], 'auto_dca');

    expect(
      () => rpc.getSwapQuote(
        poolId: 'EQX_USDT',
        inputToken: 'EQX',
        amountInAtomic: BigInt.from(100),
        feeTierBps: 15,
      ),
      throwsArgumentError,
    );

    final addLp = await rpc.addLiquidity(
      poolId: 'EQX_USDT',
      provider: 'teqx1provider0000000000000000000',
      amountAAtomic: BigInt.from(100000000),
      amountBAtomic: BigInt.from(50000000),
    );
    expect(addLp['ok'], isTrue);
    expect(backend.methodsCalled.last, 'eqx_addLiquidity');

    final rmLp = await rpc.removeLiquidity(
      poolId: 'EQX_USDT',
      provider: 'teqx1provider0000000000000000000',
      lpSharesAtomic: BigInt.from(50000000),
    );
    expect(rmLp['ok'], isTrue);
    expect(backend.methodsCalled.last, 'eqx_removeLiquidity');
  });

  test('EquinoxDexService covers fee tiers, programmable hooks, liquidity, and swap RPCs',
      () async {
    final backend = _MockDexBackend();
    final dex = EquinoxDexService(
      EquinoxRpcService(
        networkConfig: EquinoxNetworkConfig.testnet,
        httpClient: backend.createClient(),
      ),
    );

    final feeTiers = await dex.getFeeTiers(poolId: 'EQX_USDT');
    expect(feeTiers.supportedTiers.map((t) => t.feeBps), [3, 30, 90]);
    expect(feeTiers.proportionalSplit.lpReserveBps, 5000);

    final updatedPool = await dex.setPoolFeeTier(
      poolId: 'EQX_USDT',
      tier: 'high_volatility',
      dynamicEnabled: true,
    );
    expect(updatedPool.feeTier.baseFeeBps, 90);

    final hook = await dex.registerSwapHook(
      name: 'Whale Cap',
      poolId: 'EQX_USDT',
      phase: 'before_swap',
      rules: const [
        DexHookRuleSpec(type: 'max_trade_size_bps', params: {'max_pool_bps': 300}),
      ],
    );
    expect(hook.poolId, 'EQX_USDT');

    final hooksSnap = await dex.listSwapHooks(poolId: 'EQX_USDT');
    expect(hooksSnap.hooks.length, 2);

    await dex.setSwapHookEnabled(hookId: hook.hookId, enabled: false);
    await dex.removeSwapHook(hook.hookId);

    final addRes = await dex.addLiquidity(
      poolId: 'EQX_USDT',
      provider: 'teqx1provider0000000000000000000',
      amountAAtomic: BigInt.from(1000000000),
      amountBAtomic: BigInt.from(500000000),
      lockUntilHeight: 150,
    );
    expect(addRes.mintedLpShares, BigInt.from(500000000));

    final rmRes = await dex.removeLiquidity(
      poolId: 'EQX_USDT',
      provider: 'teqx1provider0000000000000000000',
      lpSharesAtomic: BigInt.from(100000000),
    );
    expect(rmRes.withdrawnAAtomic, BigInt.from(1000000000));

    final quote = await dex.getDexQuote(
      poolId: 'EQX_USDT',
      inputToken: 'EQX',
      amountInAtomic: BigInt.from(100000000),
      feeTierBps: 30,
      hookId: 'auto_dca',
    );
    expect(quote.allowed, isTrue);
    expect(quote.autoDca, isTrue);

    final exec = await dex.executeSwap(
      poolId: 'EQX_USDT',
      inputToken: 'EQX',
      amountInAtomic: BigInt.from(100000000),
      minOutputAtomic: BigInt.from(1),
      feeTierBps: 90,
      hookId: 'auto_dca',
    );
    expect(exec.status, 'SWAP_EXECUTED');
    expect(exec.quote.effectiveFeeBps, 90);
  });

  testWidgets('EqxSwapScreen displays 3 Fee Tier chips and switches across Swap, Fee Tiers, Hooks, and Liquidity tabs',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(600, 1100));

    final backend = _MockDexBackend();
    final dex = EquinoxDexService(
      EquinoxRpcService(
        networkConfig: EquinoxNetworkConfig.testnet,
        httpClient: backend.createClient(),
      ),
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxSwapScreen(
            dexService: dex,
            initialTraderAddress: 'teqx1testtrader000000000000000',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('DEX LIVE'), findsOneWidget);
    expect(find.text('Manage Liquidity'), findsOneWidget);
    expect(find.text('0.03% Stable'), findsOneWidget);
    expect(find.text('0.30% Standard'), findsOneWidget);
    expect(find.text('0.90% Volatile'), findsOneWidget);
    expect(find.text('Add a Hook'), findsOneWidget);
    expect(find.text('Standard'), findsWidgets);
    expect(find.text('Anti-Whale (2% Cap)'), findsWidgets);
    expect(find.text('Auto-DCA'), findsWidgets);
    expect(find.text('Fee Tiers'), findsOneWidget);
    expect(find.text('Hooks'), findsOneWidget);
    expect(find.text('Liquidity'), findsOneWidget);

    // Switch to EQX/USDT DEX pool, pick 0.03% Stable & Anti-Whale (2% Cap) hook
    await tester.tap(find.text('Use EQX/USDT DEX Pool'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('0.03% Stable'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Anti-Whale (2% Cap)').last);
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_getSwapQuote'));
    final lastQuoteParams = backend
        .paramsCalled[backend.methodsCalled.lastIndexOf('eqx_getSwapQuote')];
    expect(lastQuoteParams['fee_tier_bps'], 3);
    expect(lastQuoteParams['hook_id'], 'anti_whale_2pct');

    // Verify active hook badge & transparent fee split in live quotation box
    expect(find.byKey(const ValueKey('active-hook-badge')), findsOneWidget);
    expect(find.text('Hook: Anti-Whale (2% Cap)'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('LP Share (50%)'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    expect(find.text('LP Share (50%)'), findsOneWidget);
    expect(find.text('App Builder Share (33.33%)'), findsOneWidget);
    expect(find.text('Protocol Share (16.67%)'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.text('Execute DEX Swap'),
      250,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Execute DEX Swap'));
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_executeSwap'));
    expect(
      backend.paramsCalled[backend.methodsCalled.lastIndexOf('eqx_executeSwap')]
          ['fee_tier_bps'],
      3,
    );
    expect(
      backend.paramsCalled[backend.methodsCalled.lastIndexOf('eqx_executeSwap')]
          ['hook_id'],
      'anti_whale_2pct',
    );

    // Open Pool Liquidity Sheet via top Manage Liquidity button
    await tester.scrollUntilVisible(
      find.byKey(const ValueKey('manage-liquidity-btn')),
      -300,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    final revBeforeSheet = NetworkController.instance.balanceRevision;
    await tester.tap(find.byKey(const ValueKey('manage-liquidity-btn')));
    await tester.pumpAndSettle();
    expect(find.text('Pool Liquidity'), findsOneWidget);
    expect(find.text('Add tEQX + tUSDT Liquidity'), findsOneWidget);
    await tester.tap(find.text('Add tEQX + tUSDT Liquidity'));
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_addLiquidity'));
    expect(backend.methodsCalled, contains('eqx_getBalance'));
    expect(
      NetworkController.instance.balanceRevision,
      greaterThan(revBeforeSheet),
    );
    await tester.tap(find.byTooltip('Close'));
    await tester.pumpAndSettle();

    // Navigate to Fee Tiers tab and apply tier
    await tester.scrollUntilVisible(
      find.text('Fee Tiers'),
      -250,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Fee Tiers'));
    await tester.pumpAndSettle();
    expect(find.text('Dynamic Fee Tiers'), findsOneWidget);
    expect(find.text('3-Way Proportional Fee Split'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('STABLE'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('STABLE'));
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(
      find.text('Apply Fee Tier to EQX_USDT'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Apply Fee Tier to EQX_USDT'));
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_setPoolFeeTier'));

    // Navigate to Hooks tab
    await tester.scrollUntilVisible(
      find.text('Hooks'),
      -250,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Hooks'));
    await tester.pumpAndSettle();
    expect(find.text('Programmable Swap Hooks'), findsOneWidget);
    expect(find.text('Slippage Guard 2%'), findsOneWidget);

    // Navigate to Liquidity tab and supply liquidity
    await tester.scrollUntilVisible(
      find.text('Liquidity'),
      -250,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Liquidity'));
    await tester.pumpAndSettle();
    expect(find.text('Liquidity Management'), findsOneWidget);
    expect(find.text('Add Liquidity (EQX + USDT)'), findsOneWidget);
    expect(find.text('Remove Liquidity'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('Supply Liquidity'),
      250,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Supply Liquidity'));
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_addLiquidity'));
  });
}
