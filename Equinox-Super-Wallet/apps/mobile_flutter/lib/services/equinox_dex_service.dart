import 'equinox_rpc_service.dart';

class EquinoxDexException implements Exception {
  const EquinoxDexException(this.message, {this.code});

  final String message;
  final int? code;

  @override
  String toString() => message;
}

class DexFeeTierPresetInfo {
  const DexFeeTierPresetInfo({
    required this.name,
    required this.feeBps,
    required this.description,
  });

  final String name;
  final int feeBps;
  final String description;

  factory DexFeeTierPresetInfo.fromJson(Map<String, dynamic> json) {
    return DexFeeTierPresetInfo(
      name: json['name']?.toString() ?? 'standard',
      feeBps: _parseInt(json['fee_bps']) ?? 30,
      description: json['description']?.toString() ?? '',
    );
  }
}

class DexFeeSplitConfig {
  const DexFeeSplitConfig({
    required this.lpReserveBps,
    required this.builderBps,
    required this.founderTreasuryBps,
    required this.bpsDenominator,
  });

  final int lpReserveBps;
  final int builderBps;
  final int founderTreasuryBps;
  final int bpsDenominator;

  factory DexFeeSplitConfig.fromJson(Map<String, dynamic> json) {
    return DexFeeSplitConfig(
      lpReserveBps: _parseInt(json['lp_reserve_bps']) ?? 5000,
      builderBps: _parseInt(json['builder_bps']) ?? 3333,
      founderTreasuryBps: _parseInt(json['founder_treasury_bps']) ?? 1667,
      bpsDenominator: _parseInt(json['bps_denominator']) ?? 10000,
    );
  }
}

class DexPoolFeeTier {
  const DexPoolFeeTier({
    required this.tierName,
    required this.mode,
    required this.dynamicEnabled,
    required this.baseFeeBps,
    required this.minFeeBps,
    required this.maxFeeBps,
    required this.effectiveFeeBps,
    required this.volatilityEmaBps,
  });

  final String tierName;
  final String mode;
  final bool dynamicEnabled;
  final int baseFeeBps;
  final int minFeeBps;
  final int maxFeeBps;
  final int effectiveFeeBps;
  final int volatilityEmaBps;

  factory DexPoolFeeTier.fromJson(Map<String, dynamic> json) {
    return DexPoolFeeTier(
      tierName: json['tier_name']?.toString() ?? 'standard',
      mode: json['mode']?.toString() ?? 'dynamic',
      dynamicEnabled: json['dynamic_enabled'] == true,
      baseFeeBps: _parseInt(json['base_fee_bps']) ?? 30,
      minFeeBps: _parseInt(json['min_fee_bps']) ?? 3,
      maxFeeBps: _parseInt(json['max_fee_bps']) ?? 90,
      effectiveFeeBps: _parseInt(json['effective_fee_bps']) ?? 30,
      volatilityEmaBps: _parseInt(json['volatility_ema_bps']) ?? 0,
    );
  }
}

class DexFeeTiersSnapshot {
  const DexFeeTiersSnapshot({
    required this.chainId,
    required this.network,
    required this.supportedTiers,
    required this.proportionalSplit,
    required this.antiWhaleMaxDrainBps,
    required this.mempoolPendingTxns,
    required this.poolFeeTiers,
  });

  final int chainId;
  final String network;
  final List<DexFeeTierPresetInfo> supportedTiers;
  final DexFeeSplitConfig proportionalSplit;
  final int antiWhaleMaxDrainBps;
  final int mempoolPendingTxns;
  final Map<String, DexPoolFeeTier> poolFeeTiers;

  factory DexFeeTiersSnapshot.fromJson(Map<String, dynamic> json) {
    final tiersRaw = json['supported_tiers'] as List? ?? const [];
    final poolsRaw = json['pools'] as List? ?? const [];
    final poolMap = <String, DexPoolFeeTier>{};
    for (final entry in poolsRaw) {
      if (entry is Map) {
        final pid = entry['pool_id']?.toString() ?? '';
        final ft = entry['fee_tier'];
        if (pid.isNotEmpty && ft is Map) {
          poolMap[pid] = DexPoolFeeTier.fromJson(Map<String, dynamic>.from(ft));
        }
      }
    }
    return DexFeeTiersSnapshot(
      chainId: _parseInt(json['chain_id']) ?? 9333,
      network: json['network']?.toString() ?? 'testnet',
      supportedTiers: tiersRaw
          .whereType<Map>()
          .map((e) => DexFeeTierPresetInfo.fromJson(Map<String, dynamic>.from(e)))
          .toList(),
      proportionalSplit: json['proportional_split'] is Map
          ? DexFeeSplitConfig.fromJson(
              Map<String, dynamic>.from(json['proportional_split'] as Map),
            )
          : const DexFeeSplitConfig(
              lpReserveBps: 5000,
              builderBps: 3333,
              founderTreasuryBps: 1667,
              bpsDenominator: 10000,
            ),
      antiWhaleMaxDrainBps: _parseInt(json['anti_whale_max_drain_bps']) ?? 500,
      mempoolPendingTxns: _parseInt(json['mempool_pending_txns']) ?? 0,
      poolFeeTiers: poolMap,
    );
  }
}

class DexPoolInfo {
  const DexPoolInfo({
    required this.poolId,
    required this.tokenA,
    required this.tokenB,
    required this.reserveAAtomic,
    required this.reserveBAtomic,
    required this.spotPriceFp8,
    required this.totalLpShares,
    required this.feeTier,
    required this.lpFeesAAtomic,
    required this.lpFeesBAtomic,
    required this.cumulativeVolumeAAtomic,
    required this.cumulativeVolumeBAtomic,
    required this.swapCount,
    required this.autoDcaCount,
    this.providerLpSharesAtomic,
    this.providerLockUntilHeight = 0,
    this.providerLpLocked = false,
  });

  final String poolId;
  final String tokenA;
  final String tokenB;
  final BigInt reserveAAtomic;
  final BigInt reserveBAtomic;
  final BigInt spotPriceFp8;
  final BigInt totalLpShares;
  final DexPoolFeeTier feeTier;
  final BigInt lpFeesAAtomic;
  final BigInt lpFeesBAtomic;
  final BigInt cumulativeVolumeAAtomic;
  final BigInt cumulativeVolumeBAtomic;
  final int swapCount;
  final int autoDcaCount;
  final BigInt? providerLpSharesAtomic;
  final int providerLockUntilHeight;
  final bool providerLpLocked;

  double get reserveADouble =>
      reserveAAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get reserveBDouble =>
      reserveBAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get spotPrice =>
      spotPriceFp8.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get providerSharePct {
    if (providerLpSharesAtomic == null || totalLpShares <= BigInt.zero) {
      return 0;
    }
    return (providerLpSharesAtomic!.toDouble() / totalLpShares.toDouble()) * 100;
  }

  factory DexPoolInfo.fromJson(Map<String, dynamic> json) {
    final accrued = json['accrued_fees'] is Map
        ? Map<String, dynamic>.from(json['accrued_fees'] as Map)
        : const <String, dynamic>{};
    return DexPoolInfo(
      poolId: json['pool_id']?.toString() ?? '',
      tokenA: json['token_a']?.toString() ?? '',
      tokenB: json['token_b']?.toString() ?? '',
      reserveAAtomic: _parseBigInt(json['reserve_a_atomic']),
      reserveBAtomic: _parseBigInt(json['reserve_b_atomic']),
      spotPriceFp8: _parseBigInt(json['spot_price_fp8']),
      totalLpShares: _parseBigInt(json['total_lp_shares']),
      feeTier: json['fee_tier'] is Map
          ? DexPoolFeeTier.fromJson(
              Map<String, dynamic>.from(json['fee_tier'] as Map),
            )
          : const DexPoolFeeTier(
              tierName: 'standard',
              mode: 'dynamic',
              dynamicEnabled: true,
              baseFeeBps: 30,
              minFeeBps: 3,
              maxFeeBps: 90,
              effectiveFeeBps: 30,
              volatilityEmaBps: 0,
            ),
      lpFeesAAtomic: _parseBigInt(accrued['lp_fees_a_atomic']),
      lpFeesBAtomic: _parseBigInt(accrued['lp_fees_b_atomic']),
      cumulativeVolumeAAtomic: _parseBigInt(json['cumulative_volume_a_atomic']),
      cumulativeVolumeBAtomic: _parseBigInt(json['cumulative_volume_b_atomic']),
      swapCount: _parseInt(json['swap_count']) ?? 0,
      autoDcaCount: _parseInt(json['auto_dca_count']) ?? 0,
      providerLpSharesAtomic: json.containsKey('provider_lp_shares_atomic')
          ? _parseBigInt(json['provider_lp_shares_atomic'])
          : null,
      providerLockUntilHeight:
          _parseInt(json['provider_lock_until_height']) ?? 0,
      providerLpLocked: json['provider_lp_locked'] == true,
    );
  }
}

class DexHookRuleSpec {
  const DexHookRuleSpec({required this.type, required this.params});

  final String type;
  final Map<String, dynamic> params;

  Map<String, dynamic> toJson() => <String, dynamic>{'type': type, ...params};

  factory DexHookRuleSpec.fromJson(Map<String, dynamic> json) {
    final copy = Map<String, dynamic>.from(json);
    final type = copy.remove('type')?.toString() ?? 'emit_event';
    return DexHookRuleSpec(type: type, params: copy);
  }

  String get summary {
    switch (type) {
      case 'max_slippage_bps':
        return 'Max Slippage: ${params['max_bps']} bps';
      case 'max_trade_size_bps':
        return 'Max Trade Size: ${params['max_pool_bps']} bps';
      case 'cooldown_blocks':
        return 'Cooldown: ${params['min_blocks']} blocks';
      case 'address_allowlist':
        return 'Allowlist (${(params['addresses'] as List?)?.length ?? 0})';
      case 'address_denylist':
        return 'Denylist (${(params['addresses'] as List?)?.length ?? 0})';
      case 'dynamic_fee_override':
        return 'Fee Override: ${params['fee_bps']} bps (>= ${params['min_volume_atomic']})';
      case 'fee_surcharge_bps':
        return 'Fee Delta: ${params['delta_bps']} bps';
      case 'min_chain_height':
        return 'Min Block: #${params['min_height']}';
      case 'circuit_breaker_bps':
        return 'Circuit Breaker: ${params['max_price_move_bps']} bps';
      case 'protocol_cashback_bps':
        return 'Cashback Rebate: ${params['rebate_bps']} bps';
      case 'emit_event':
        return 'Emit Event: ${params['tag']}';
      default:
        return type;
    }
  }
}

class DexSwapHook {
  const DexSwapHook({
    required this.hookId,
    required this.name,
    required this.poolId,
    required this.owner,
    required this.phase,
    required this.priority,
    required this.enabled,
    required this.rules,
    required this.executionCount,
    required this.revertCount,
    required this.lastExecutedHeight,
    required this.createdHeight,
  });

  final String hookId;
  final String name;
  final String poolId;
  final String owner;
  final String phase;
  final int priority;
  final bool enabled;
  final List<DexHookRuleSpec> rules;
  final int executionCount;
  final int revertCount;
  final int lastExecutedHeight;
  final int createdHeight;

  factory DexSwapHook.fromJson(Map<String, dynamic> json) {
    final rulesRaw = json['rules'] as List? ?? const [];
    return DexSwapHook(
      hookId: json['hook_id']?.toString() ?? '',
      name: json['name']?.toString() ?? '',
      poolId: json['pool_id']?.toString() ?? '',
      owner: json['owner']?.toString() ?? '',
      phase: json['phase']?.toString() ?? 'before_swap',
      priority: _parseInt(json['priority']) ?? 10,
      enabled: json['enabled'] != false,
      rules: rulesRaw
          .whereType<Map>()
          .map((r) => DexHookRuleSpec.fromJson(Map<String, dynamic>.from(r)))
          .toList(),
      executionCount: _parseInt(json['execution_count']) ?? 0,
      revertCount: _parseInt(json['revert_count']) ?? 0,
      lastExecutedHeight: _parseInt(json['last_executed_height']) ?? 0,
      createdHeight: _parseInt(json['created_height']) ?? 0,
    );
  }
}

class DexHooksSnapshot {
  const DexHooksSnapshot({required this.builtInHooks, required this.hooks});

  final List<String> builtInHooks;
  final List<DexSwapHook> hooks;

  factory DexHooksSnapshot.fromJson(Map<String, dynamic> json) {
    final builtIn = (json['built_in_hooks'] as List? ?? const [])
        .map((e) => e.toString())
        .toList();
    final hooksRaw = json['hooks'] as List? ?? const [];
    return DexHooksSnapshot(
      builtInHooks: builtIn.isEmpty
          ? const ['standard', 'anti_whale_2pct', 'auto_dca', '@<handle>.eqx']
          : builtIn,
      hooks: hooksRaw
          .whereType<Map>()
          .map((h) => DexSwapHook.fromJson(Map<String, dynamic>.from(h)))
          .toList(),
    );
  }
}

class DexHookLog {
  const DexHookLog({
    required this.hookId,
    required this.poolId,
    required this.phase,
    required this.trader,
    required this.allowed,
    required this.effectiveFeeBps,
    required this.rebateAtomic,
    required this.events,
    required this.revertReason,
    required this.blockHeight,
    required this.timestamp,
  });

  final String hookId;
  final String poolId;
  final String phase;
  final String trader;
  final bool allowed;
  final int effectiveFeeBps;
  final BigInt rebateAtomic;
  final List<String> events;
  final String? revertReason;
  final int blockHeight;
  final int timestamp;

  factory DexHookLog.fromJson(Map<String, dynamic> json) {
    return DexHookLog(
      hookId: json['hook_id']?.toString() ?? '',
      poolId: json['pool_id']?.toString() ?? '',
      phase: json['phase']?.toString() ?? '',
      trader: json['trader']?.toString() ?? '',
      allowed: json['allowed'] == true,
      effectiveFeeBps: _parseInt(json['effective_fee_bps']) ?? 0,
      rebateAtomic: _parseBigInt(json['rebate_atomic']),
      events: (json['events'] as List? ?? const [])
          .map((e) => e.toString())
          .toList(),
      revertReason: json['revert_reason']?.toString(),
      blockHeight: _parseInt(json['block_height']) ?? 0,
      timestamp: _parseInt(json['timestamp']) ?? 0,
    );
  }
}

class DexSwapQuote {
  const DexSwapQuote({
    required this.poolId,
    required this.hookId,
    required this.autoDca,
    required this.inputToken,
    required this.outputToken,
    required this.allowed,
    required this.revertReason,
    required this.baseDynamicFeeBps,
    required this.effectiveFeeBps,
    required this.amountInAtomic,
    required this.estimatedOutputAtomic,
    required this.totalFeeAtomic,
    required this.lpFeeAtomic,
    required this.builderFeeAtomic,
    required this.founderFeeAtomic,
    required this.rebateAtomic,
    required this.priceImpactBps,
    required this.reserveDrainBps,
    required this.triggeredHooks,
    required this.emittedEvents,
  });

  final String poolId;
  final String hookId;
  final bool autoDca;
  final String inputToken;
  final String outputToken;
  final bool allowed;
  final String? revertReason;
  final int baseDynamicFeeBps;
  final int effectiveFeeBps;
  final BigInt amountInAtomic;
  final BigInt estimatedOutputAtomic;
  final BigInt totalFeeAtomic;
  final BigInt lpFeeAtomic;
  final BigInt builderFeeAtomic;
  final BigInt founderFeeAtomic;
  final BigInt rebateAtomic;
  final int priceImpactBps;
  final int reserveDrainBps;
  final List<String> triggeredHooks;
  final List<String> emittedEvents;

  double get amountInDouble =>
      amountInAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get estimatedOutputDouble =>
      estimatedOutputAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get totalFeeDouble =>
      totalFeeAtomic.toDouble() / EquinoxRpcService.atomicUnitsPerEqx;

  double get effectiveFeePct => effectiveFeeBps / 100.0;

  double get priceImpactPct => priceImpactBps / 100.0;

  factory DexSwapQuote.fromJson(Map<String, dynamic> json) {
    final split = json['fee_split'] is Map
        ? Map<String, dynamic>.from(json['fee_split'] as Map)
        : const <String, dynamic>{};
    return DexSwapQuote(
      poolId: json['pool_id']?.toString() ?? '',
      hookId: json['hook_id']?.toString() ?? 'standard',
      autoDca: json['auto_dca'] == true,
      inputToken: json['input_token']?.toString() ?? '',
      outputToken: json['output_token']?.toString() ?? '',
      allowed: json['allowed'] != false,
      revertReason: json['revert_reason']?.toString(),
      baseDynamicFeeBps: _parseInt(json['base_dynamic_fee_bps']) ?? 30,
      effectiveFeeBps: _parseInt(json['effective_fee_bps']) ?? 30,
      amountInAtomic: _parseBigInt(json['amount_in_atomic']),
      estimatedOutputAtomic: _parseBigInt(
        json['estimated_output_atomic'] ?? json['amount_out_atomic'],
      ),
      totalFeeAtomic: _parseBigInt(json['total_fee_atomic']),
      lpFeeAtomic: _parseBigInt(split['lp_fee_atomic']),
      builderFeeAtomic: _parseBigInt(split['builder_fee_atomic']),
      founderFeeAtomic: _parseBigInt(split['founder_fee_atomic']),
      rebateAtomic: _parseBigInt(json['rebate_atomic']),
      priceImpactBps: _parseInt(json['price_impact_bps']) ?? 0,
      reserveDrainBps: _parseInt(json['reserve_drain_bps']) ?? 0,
      triggeredHooks: (json['triggered_hooks'] as List? ?? const [])
          .map((e) => e.toString())
          .toList(),
      emittedEvents: (json['emitted_events'] as List? ?? const [])
          .map((e) => e.toString())
          .toList(),
    );
  }
}

class DexSwapExecution {
  const DexSwapExecution({
    required this.status,
    required this.quote,
    required this.autoDcaCount,
    required this.newReserveAAtomic,
    required this.newReserveBAtomic,
    required this.volatilityEmaBps,
  });

  final String status;
  final DexSwapQuote quote;
  final int autoDcaCount;
  final BigInt newReserveAAtomic;
  final BigInt newReserveBAtomic;
  final int volatilityEmaBps;

  factory DexSwapExecution.fromJson(Map<String, dynamic> json) {
    return DexSwapExecution(
      status: json['status']?.toString() ?? 'SWAP_EXECUTED',
      quote: DexSwapQuote.fromJson(json),
      autoDcaCount: _parseInt(json['auto_dca_count']) ?? 0,
      newReserveAAtomic: _parseBigInt(json['new_reserve_a_atomic']),
      newReserveBAtomic: _parseBigInt(json['new_reserve_b_atomic']),
      volatilityEmaBps: _parseInt(json['volatility_ema_bps']) ?? 0,
    );
  }
}

class DexLiquidityCommitResult {
  const DexLiquidityCommitResult({
    required this.poolId,
    required this.provider,
    required this.mintedLpShares,
    required this.reserveAAtomic,
    required this.reserveBAtomic,
    required this.totalLpShares,
  });

  final String poolId;
  final String provider;
  final BigInt mintedLpShares;
  final BigInt reserveAAtomic;
  final BigInt reserveBAtomic;
  final BigInt totalLpShares;

  factory DexLiquidityCommitResult.fromJson(Map<String, dynamic> json) {
    return DexLiquidityCommitResult(
      poolId: json['pool_id']?.toString() ?? '',
      provider: json['provider']?.toString() ?? '',
      mintedLpShares: _parseBigInt(json['minted_lp_shares']),
      reserveAAtomic: _parseBigInt(json['reserve_a_atomic']),
      reserveBAtomic: _parseBigInt(json['reserve_b_atomic']),
      totalLpShares: _parseBigInt(json['total_lp_shares']),
    );
  }
}

class DexLiquidityWithdrawResult {
  const DexLiquidityWithdrawResult({
    required this.poolId,
    required this.provider,
    required this.withdrawnAAtomic,
    required this.withdrawnBAtomic,
    required this.reserveAAtomic,
    required this.reserveBAtomic,
  });

  final String poolId;
  final String provider;
  final BigInt withdrawnAAtomic;
  final BigInt withdrawnBAtomic;
  final BigInt reserveAAtomic;
  final BigInt reserveBAtomic;

  factory DexLiquidityWithdrawResult.fromJson(Map<String, dynamic> json) {
    return DexLiquidityWithdrawResult(
      poolId: json['pool_id']?.toString() ?? '',
      provider: json['provider']?.toString() ?? '',
      withdrawnAAtomic: _parseBigInt(json['withdrawn_a_atomic']),
      withdrawnBAtomic: _parseBigInt(json['withdrawn_b_atomic']),
      reserveAAtomic: _parseBigInt(json['reserve_a_atomic']),
      reserveBAtomic: _parseBigInt(json['reserve_b_atomic']),
    );
  }
}

class EquinoxDexService {
  EquinoxDexService(this.rpc);

  final EquinoxRpcService rpc;

  static BigInt decimalToAtomic(String input) =>
      EquinoxRpcService.parseDecimalEqxToAtomic(input);

  static String formatAtomic(BigInt atomic, {int decimals = 4}) {
    final full = EquinoxRpcService.formatAtomicToEqx(atomic);
    if (decimals >= 8) return full;
    final parts = full.split('.');
    return '${parts[0]}.${parts[1].substring(0, decimals.clamp(0, 8))}';
  }

  Future<Map<String, dynamic>> _callChecked(String method, Object params) async {
    final res = await rpc.callRpc(method, params);
    final err = res['error'];
    if (err != null) {
      if (err is Map) {
        final code = _parseInt(err['code']);
        final msg = err['message']?.toString() ?? err.toString();
        throw EquinoxDexException(msg, code: code);
      }
      throw EquinoxDexException(err.toString());
    }
    final result = res['result'];
    if (result is Map) {
      return Map<String, dynamic>.from(result);
    }
    throw const EquinoxDexException('Unexpected DEX JSON-RPC response');
  }

  Future<DexFeeTiersSnapshot> getFeeTiers({String? poolId}) async {
    final params = <String, dynamic>{
      if (poolId != null && poolId.trim().isNotEmpty) 'pool_id': poolId.trim(),
    };
    final result = await _callChecked('eqx_getFeeTiers', params);
    return DexFeeTiersSnapshot.fromJson(result);
  }

  Future<DexPoolInfo> setPoolFeeTier({
    required String poolId,
    String? tier,
    int? baseFeeBps,
    bool dynamicEnabled = true,
  }) async {
    final params = <String, dynamic>{
      'pool_id': poolId.trim(),
      'dynamic_enabled': dynamicEnabled,
      if (tier != null && tier.trim().isNotEmpty) 'tier': tier.trim(),
      if (baseFeeBps != null) 'base_fee_bps': baseFeeBps,
    };
    final result = await _callChecked('eqx_setPoolFeeTier', params);
    final pool = result['pool'];
    if (pool is Map) {
      return DexPoolInfo.fromJson(Map<String, dynamic>.from(pool));
    }
    throw const EquinoxDexException('Missing pool in eqx_setPoolFeeTier result');
  }

  Future<List<DexPoolInfo>> listPools({String? provider}) async {
    final params = <String, dynamic>{
      if (provider != null && provider.trim().isNotEmpty)
        'provider': provider.trim(),
    };
    final result = await _callChecked('eqx_listPools', params);
    final list = result['pools'] as List? ?? const [];
    return list
        .whereType<Map>()
        .map((e) => DexPoolInfo.fromJson(Map<String, dynamic>.from(e)))
        .toList();
  }

  Future<DexPoolInfo> getPoolInfo({
    required String poolId,
    String? provider,
  }) async {
    final params = <String, dynamic>{
      'pool_id': poolId.trim(),
      if (provider != null && provider.trim().isNotEmpty)
        'provider': provider.trim(),
    };
    final result = await _callChecked('eqx_getPoolInfo', params);
    return DexPoolInfo.fromJson(result);
  }

  Future<DexPoolInfo> createPool({
    required String tokenA,
    required String tokenB,
    String? poolId,
    String? tier,
    int? baseFeeBps,
    bool dynamicEnabled = true,
    BigInt? amountAAtomic,
    BigInt? amountBAtomic,
    String? provider,
  }) async {
    final params = <String, dynamic>{
      'token_a': tokenA.trim().toUpperCase(),
      'token_b': tokenB.trim().toUpperCase(),
      'dynamic_enabled': dynamicEnabled,
      if (poolId != null && poolId.trim().isNotEmpty) 'pool_id': poolId.trim(),
      if (tier != null && tier.trim().isNotEmpty) 'tier': tier.trim(),
      if (baseFeeBps != null) 'base_fee_bps': baseFeeBps,
      if (amountAAtomic != null && amountAAtomic > BigInt.zero)
        'amount_a_atomic': amountAAtomic.toString(),
      if (amountBAtomic != null && amountBAtomic > BigInt.zero)
        'amount_b_atomic': amountBAtomic.toString(),
      if (provider != null && provider.trim().isNotEmpty)
        'provider': provider.trim(),
    };
    final result = await _callChecked('eqx_createPool', params);
    final pool = result['pool'];
    if (pool is Map) {
      return DexPoolInfo.fromJson(Map<String, dynamic>.from(pool));
    }
    throw const EquinoxDexException('Missing pool in eqx_createPool result');
  }

  Future<DexLiquidityCommitResult> addLiquidity({
    required String poolId,
    required String provider,
    required BigInt amountAAtomic,
    required BigInt amountBAtomic,
    int? lockUntilHeight,
  }) async {
    final result = await rpc.addLiquidity(
      poolId: poolId,
      provider: provider,
      amountAAtomic: amountAAtomic,
      amountBAtomic: amountBAtomic,
      lockUntilHeight: lockUntilHeight,
    );
    return DexLiquidityCommitResult.fromJson(result);
  }

  Future<DexLiquidityWithdrawResult> removeLiquidity({
    required String poolId,
    required String provider,
    required BigInt lpSharesAtomic,
  }) async {
    final result = await rpc.removeLiquidity(
      poolId: poolId,
      provider: provider,
      lpSharesAtomic: lpSharesAtomic,
    );
    return DexLiquidityWithdrawResult.fromJson(result);
  }

  Future<DexHooksSnapshot> listSwapHooks({
    String? poolId,
    String? phase,
  }) async {
    final params = <String, dynamic>{
      if (poolId != null && poolId.trim().isNotEmpty) 'pool_id': poolId.trim(),
      if (phase != null && phase.trim().isNotEmpty) 'phase': phase.trim(),
    };
    final result = await _callChecked('eqx_listSwapHooks', params);
    return DexHooksSnapshot.fromJson(result);
  }

  Future<DexSwapHook> registerSwapHook({
    required String name,
    required String poolId,
    String? owner,
    required String phase,
    int priority = 10,
    bool enabled = true,
    String? hookId,
    required List<DexHookRuleSpec> rules,
  }) async {
    final params = <String, dynamic>{
      'name': name.trim(),
      'pool_id': poolId.trim(),
      'phase': phase.trim(),
      'priority': priority,
      'enabled': enabled,
      'rules': rules.map((r) => r.toJson()).toList(),
      if (owner != null && owner.trim().isNotEmpty) 'owner': owner.trim(),
      if (hookId != null && hookId.trim().isNotEmpty) 'hook_id': hookId.trim(),
    };
    final result = await _callChecked('eqx_registerSwapHook', params);
    final hook = result['hook'];
    if (hook is Map) {
      return DexSwapHook.fromJson(Map<String, dynamic>.from(hook));
    }
    throw const EquinoxDexException(
      'Missing hook in eqx_registerSwapHook result',
    );
  }

  Future<DexSwapHook> setSwapHookEnabled({
    required String hookId,
    required bool enabled,
  }) async {
    final result = await _callChecked('eqx_setSwapHookEnabled', <String, dynamic>{
      'hook_id': hookId.trim(),
      'enabled': enabled,
    });
    final hook = result['hook'];
    if (hook is Map) {
      return DexSwapHook.fromJson(Map<String, dynamic>.from(hook));
    }
    throw const EquinoxDexException(
      'Missing hook in eqx_setSwapHookEnabled result',
    );
  }

  Future<String> removeSwapHook(String hookId) async {
    final result = await _callChecked('eqx_removeSwapHook', <String, dynamic>{
      'hook_id': hookId.trim(),
    });
    return result['removed_hook_id']?.toString() ?? hookId;
  }

  Future<List<DexHookLog>> getSwapHookLogs({
    String? poolId,
    int limit = 25,
  }) async {
    final params = <String, dynamic>{
      if (poolId != null && poolId.trim().isNotEmpty) 'pool_id': poolId.trim(),
      'limit': limit,
    };
    final result = await _callChecked('eqx_getSwapHookLogs', params);
    final list = result['logs'] as List? ?? const [];
    return list
        .whereType<Map>()
        .map((e) => DexHookLog.fromJson(Map<String, dynamic>.from(e)))
        .toList();
  }

  Future<DexSwapQuote> getDexQuote({
    required String poolId,
    required String inputToken,
    required BigInt amountInAtomic,
    int feeTierBps = 30,
    BigInt? minOutputAtomic,
    String hookId = 'standard',
    String? trader,
  }) async {
    final result = await rpc.getSwapQuote(
      poolId: poolId,
      inputToken: inputToken,
      amountInAtomic: amountInAtomic,
      feeTierBps: feeTierBps,
      hookId: hookId,
      minOutputAtomic: minOutputAtomic,
      trader: trader,
    );
    return DexSwapQuote.fromJson(result);
  }

  Future<DexSwapExecution> executeSwap({
    required String poolId,
    required String inputToken,
    required BigInt amountInAtomic,
    required BigInt minOutputAtomic,
    int feeTierBps = 30,
    String hookId = 'standard',
    String? trader,
  }) async {
    final result = await rpc.executeSwap(
      poolId: poolId,
      inputToken: inputToken,
      amountInAtomic: amountInAtomic,
      minOutputAtomic: minOutputAtomic,
      feeTierBps: feeTierBps,
      hookId: hookId,
      trader: trader,
    );
    return DexSwapExecution.fromJson(result);
  }
}

int? _parseInt(dynamic raw) {
  if (raw is int) return raw;
  if (raw is num) return raw.toInt();
  if (raw is String) return int.tryParse(raw.trim());
  return null;
}

BigInt _parseBigInt(dynamic raw) {
  if (raw == null) return BigInt.zero;
  if (raw is BigInt) return raw;
  if (raw is int) return BigInt.from(raw);
  if (raw is num) return BigInt.from(raw.truncate());
  if (raw is String) return BigInt.tryParse(raw.trim()) ?? BigInt.zero;
  return BigInt.zero;
}
