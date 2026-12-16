import 'dart:convert';

import 'package:equinox_super_wallet/eqx_launchpad_tab.dart';
import 'package:equinox_super_wallet/services/equinox_launchpad_service.dart';
import 'package:equinox_super_wallet/services/equinox_rpc_service.dart';
import 'package:equinox_super_wallet/services/network_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

class _MockLaunchpadBackend {
  final List<String> methodsCalled = [];
  final List<Map<String, dynamic>> paramsCalled = [];

  final List<Map<String, dynamic>> launches = [
    {
      'launch_id': 'launch_eqai_001',
      'mode': 'custom_fair_auction',
      'quote_asset': 'tEQX',
      'name': 'Equinox AI',
      'symbol': 'EQAI',
      'decimals': 8,
      'creator': 'teqx1creator000000000000000000',
      'status': 'ACTIVE',
      'fair_launch_invariants': {
        'zero_insider_premine': true,
        'uniform_clearing_price': true,
        'anti_whale_per_wallet_cap': true,
        'lp_lock_blocks': 250,
        'vesting_lock_secs': 2592000,
      },
      'fees': {'creator_fee_bps': 0, 'builder_fee_bps': 0},
      'total_supply_atomic': '100000000000000',
      'sale_allocation_atomic': '70000000000000',
      'lp_allocation_atomic': '30000000000000',
      'soft_cap_eqx_atomic': '10000000000',
      'hard_cap_eqx_atomic': '50000000000',
      'min_contribution_atomic': '100000000',
      'max_buy_cap_atomic': '20000000000',
      'total_raised_atomic': '20000000000',
      'progress_bps': 4000,
      'progress_percent': '40.00%',
      'clearing_price_eqx_fp8': '28571',
      'contributor_count': 2,
      'pool_id': null,
      'hook_id': null,
      'finalized': false,
      'cancelled': false,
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

  Map<String, dynamic> _handle(String method, Map<String, dynamic> params) {
    switch (method) {
      case 'eqx_getLaunches':
        return {
          'chain_id': 9333,
          'network': 'testnet',
          'count': launches.length,
          'active_count': launches.where((l) => l['status'] == 'ACTIVE').length,
          'completed_count':
              launches.where((l) => l['status'] == 'FINALIZED').length,
          'total_raised_teqx_atomic': '20000000000',
          'total_raised_tusdt_atomic': '0',
          'launches': launches,
        };
      case 'eqx_getLaunchInfo':
        final lid = params['launch_id']?.toString();
        final found = Map<String, dynamic>.from(
          launches.firstWhere((l) => l['launch_id'] == lid),
        );
        if (params['contributor'] != null) {
          found['contributor'] = {
            'address': params['contributor'],
            'contributed_atomic': '5000000000',
            'estimated_tokens_atomic': '17500000000000',
            'claimed_tokens_atomic': '0',
            'refunded': false,
            'last_contribute_height': 42,
          };
        }
        return {'chain_id': 9333, 'launch': found};
      case 'eqx_createLaunch':
        final created = {
          'launch_id': 'launch_${params['symbol']?.toString().toLowerCase()}_002',
          'mode': params['mode'] ?? 'custom_fair_auction',
          'quote_asset': params['quote_asset'] ?? 'tEQX',
          'name': params['name'],
          'symbol': params['symbol'],
          'decimals': 8,
          'creator': params['creator'],
          'status': params['mode'] == 'instant_community'
              ? 'FINALIZED'
              : 'ACTIVE',
          'fair_launch_invariants': {
            'zero_insider_premine': true,
            'uniform_clearing_price': true,
            'anti_whale_per_wallet_cap': true,
            'lp_lock_blocks': params['lp_lock_blocks'] ?? 250,
            'vesting_lock_secs': 2592000,
          },
          'fees': {
            'creator_fee_bps': params['creator_fee_bps'] ?? 0,
            'builder_fee_bps': params['builder_fee_bps'] ?? 0,
          },
          'total_supply_atomic': params['total_supply_atomic'] ?? '100000000000000',
          'sale_allocation_atomic': params['sale_allocation_atomic'] ?? '0',
          'lp_allocation_atomic': params['lp_allocation_atomic'] ?? '0',
          'soft_cap_eqx_atomic': params['soft_cap_eqx_atomic'] ?? '0',
          'hard_cap_eqx_atomic': params['hard_cap_eqx_atomic'] ?? '0',
          'min_contribution_atomic': '100000000',
          'max_buy_cap_atomic': params['max_buy_cap_atomic'] ?? '0',
          'total_raised_atomic': '0',
          'progress_bps': 0,
          'progress_percent': '0.00%',
          'clearing_price_eqx_fp8': '0',
          'contributor_count': 0,
          'pool_id': params['mode'] == 'instant_community'
              ? '${params['symbol']}_EQX'
              : null,
          'finalized': params['mode'] == 'instant_community',
          'cancelled': false,
        };
        launches.add(created);
        return {'ok': true, 'chain_id': 9333, 'launch': created};
      case 'eqx_contributeLaunch':
        final lid = params['launch_id']?.toString();
        final found = launches.firstWhere((l) => l['launch_id'] == lid);
        final prev = BigInt.parse(found['total_raised_atomic'].toString());
        final add = BigInt.parse(params['amount_atomic'].toString());
        final next = prev + add;
        found['total_raised_atomic'] = next.toString();
        found['progress_bps'] = 4500;
        found['progress_percent'] = '45.00%';
        return {
          'ok': true,
          'chain_id': 9333,
          'launch_id': lid,
          'status': 'ACTIVE',
          'total_raised_atomic': next.toString(),
          'progress_bps': 4500,
          'auto_seeded_pool': false,
        };
      case 'eqx_finalizeLaunch':
        final lid = params['launch_id']?.toString();
        final found = launches.firstWhere((l) => l['launch_id'] == lid);
        found['status'] = 'FINALIZED';
        found['finalized'] = true;
        found['pool_id'] = '${found['symbol']}_EQX';
        return {'ok': true, 'chain_id': 9333, 'launch': found};
      case 'eqx_claimLaunchTokens':
        return {
          'ok': true,
          'claimed_tokens_atomic': '17500000000000',
        };
      case 'eqx_refundLaunchpad':
        return {'ok': true, 'refunded_eqx_atomic': '5000000000'};
      case 'eqx_cancelFairLaunch':
        final lid = params['launch_id']?.toString();
        final found = launches.firstWhere((l) => l['launch_id'] == lid);
        found['status'] = 'CANCELLED';
        found['cancelled'] = true;
        return {'ok': true, 'chain_id': 9333, 'launch': found};
      default:
        return {'ok': true};
    }
  }
}

void main() {
  test('EquinoxLaunchpadService covers Testnet 9333 Fair Launchpad RPCs',
      () async {
    final backend = _MockLaunchpadBackend();
    final service = EquinoxLaunchpadService(
      EquinoxRpcService(
        networkConfig: EquinoxNetworkConfig.testnet,
        httpClient: backend.createClient(),
      ),
    );

    final snap = await service.getLaunches();
    expect(snap.chainId, 9333);
    expect(snap.count, 1);
    expect(snap.launches.first.symbol, 'EQAI');

    final contrib = await service.contribute(
      launchId: 'launch_eqai_001',
      contributor: 'teqx1buyer0000000000000000000',
      amountAtomic: BigInt.from(2500000000),
    );
    expect(contrib['ok'], isTrue);

    final finalized = await service.finalize(launchId: 'launch_eqai_001');
    expect(finalized.status, 'FINALIZED');
    expect(finalized.poolId, 'EQAI_EQX');

    final claimed = await service.claimTokens(
      launchId: 'launch_eqai_001',
      contributor: 'teqx1buyer0000000000000000000',
    );
    expect(claimed['claimed_tokens_atomic'], '17500000000000');

    final createdInstant = await service.createLaunch(
      mode: 'instant_community',
      quoteAsset: 'tEQX',
      name: 'Equinox Meme',
      symbol: 'EQMX',
      creator: 'teqx1creator000000000000000000',
      totalSupplyAtomic: BigInt.from(1000000) * BigInt.from(100000000),
      lpAllocationAtomic: BigInt.from(1000000) * BigInt.from(100000000),
      initialEqxLiquidityAtomic: BigInt.from(500) * BigInt.from(100000000),
      creatorFeeBps: 50,
      builderFeeBps: 25,
    );
    expect(createdInstant.poolId, 'EQMX_EQX');
  });

  testWidgets(
      'EqxLaunchpadTab loads live Testnet 9333 campaigns, contributes, and creates new Fair Launch',
      (tester) async {
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.binding.setSurfaceSize(const Size(600, 1000));

    NetworkController.instance.resetForTesting(
      network: EquinoxNetwork.testnet,
      backgroundPollingEnabled: false,
    );

    final backend = _MockLaunchpadBackend();
    final service = EquinoxLaunchpadService(
      EquinoxRpcService(
        networkConfig: EquinoxNetworkConfig.testnet,
        httpClient: backend.createClient(),
      ),
    );

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: EqxLaunchpadTab(
            launchpadService: service,
            initialUserAddress: 'teqx1creator000000000000000000',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Active Launches'), findsOneWidget);
    expect(find.text('Equinox AI'), findsOneWidget);
    expect(find.textContaining('EQAI'), findsWidgets);
    expect(find.text('Fair Auction'), findsOneWidget);
    expect(find.text('Per-Wallet Cap'), findsOneWidget);
    expect(find.text('40.00%'), findsOneWidget);
    expect(find.text('Raised tEQX'), findsOneWidget);
    expect(find.text('Participate'), findsOneWidget);

    // Tap Participate button -> open LaunchCampaignSheet & contribute tEQX
    await tester.tap(find.text('Participate'));
    await tester.pumpAndSettle();
    expect(find.text('Contribute tEQX'), findsOneWidget);
    final revBefore = NetworkController.instance.balanceRevision;
    await tester.tap(find.text('Contribute tEQX'));
    await tester.pumpAndSettle();
    expect(backend.methodsCalled, contains('eqx_contributeLaunch'));
    expect(NetworkController.instance.balanceRevision, greaterThan(revBefore));
    await tester.tap(find.byTooltip('Close'));
    await tester.pumpAndSettle();

    // Open "Launch a Token" modal -> verify Custom Fair Auction with configurable Vesting Lock + balance refresh
    await tester.tap(find.byKey(const ValueKey('launch-a-token-btn')));
    await tester.pumpAndSettle();
    expect(find.text('Launch a Token'), findsNWidgets(2));
    expect(find.text('Fair Auction'), findsWidgets);
    expect(find.text('Instant Launch'), findsOneWidget);

    await tester.enterText(
      find.widgetWithText(TextField, 'e.g. Equinox AI'),
      'Equinox Nova',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'e.g. EQAI'),
      'EQNV',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'Vesting Lock (Days, min 30)'),
      '45',
    );
    final revBeforeLaunch = NetworkController.instance.balanceRevision;
    await tester.tap(find.text('Deploy Fair Auction'));
    await tester.pumpAndSettle();

    expect(backend.methodsCalled, contains('eqx_createLaunch'));
    final fairParams = backend
        .paramsCalled[backend.methodsCalled.lastIndexOf('eqx_createLaunch')];
    expect(fairParams['mode'], 'custom_fair_auction');
    expect(fairParams['vesting_lock_secs'], 45 * 86400);
    expect(
      NetworkController.instance.balanceRevision,
      greaterThan(revBeforeLaunch),
    );
    expect(find.text('Equinox Nova'), findsOneWidget);

    // Open "Launch a Token" modal -> Instant Launch with Default Preset & auto-liquidity pool
    await tester.tap(find.byKey(const ValueKey('launch-a-token-btn')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Instant Launch'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Default Preset'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'e.g. Equinox AI'),
      'Equinox Pulse',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'e.g. EQAI'),
      'EQPL',
    );
    final revBeforeInstant = NetworkController.instance.balanceRevision;
    await tester.tap(find.text('Deploy Instant Launch'));
    await tester.pumpAndSettle();

    final instantParams = backend
        .paramsCalled[backend.methodsCalled.lastIndexOf('eqx_createLaunch')];
    expect(instantParams['mode'], 'instant_community');
    expect(instantParams['creator_fee_bps'], 50);
    expect(instantParams['builder_fee_bps'], 25);
    expect(
      NetworkController.instance.balanceRevision,
      greaterThan(revBeforeInstant),
    );
    expect(find.text('Equinox Pulse'), findsOneWidget);
    expect(find.text('Instant Launch'), findsWidgets);
  });
}
