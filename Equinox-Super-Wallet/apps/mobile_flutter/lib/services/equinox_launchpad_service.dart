import 'equinox_rpc_service.dart';

class LaunchpadContributorInfo {
  const LaunchpadContributorInfo({
    required this.address,
    required this.contributedAtomic,
    required this.estimatedTokensAtomic,
    required this.claimedTokensAtomic,
    required this.refunded,
    required this.lastContributeHeight,
  });

  final String address;
  final BigInt contributedAtomic;
  final BigInt estimatedTokensAtomic;
  final BigInt claimedTokensAtomic;
  final bool refunded;
  final int lastContributeHeight;

  factory LaunchpadContributorInfo.fromJson(Map<String, dynamic> json) {
    return LaunchpadContributorInfo(
      address: json['address']?.toString() ?? '',
      contributedAtomic: _parseBigInt(json['contributed_atomic']),
      estimatedTokensAtomic: _parseBigInt(json['estimated_tokens_atomic']),
      claimedTokensAtomic: _parseBigInt(json['claimed_tokens_atomic']),
      refunded: json['refunded'] == true,
      lastContributeHeight: _parseInt(json['last_contribute_height']) ?? 0,
    );
  }
}

class LaunchpadCampaign {
  const LaunchpadCampaign({
    required this.launchId,
    required this.mode,
    required this.quoteAsset,
    required this.name,
    required this.symbol,
    required this.decimals,
    required this.creator,
    required this.status,
    required this.totalSupplyAtomic,
    required this.saleAllocationAtomic,
    required this.lpAllocationAtomic,
    required this.softCapAtomic,
    required this.hardCapAtomic,
    required this.minContributionAtomic,
    required this.maxBuyCapAtomic,
    required this.totalRaisedAtomic,
    required this.progressBps,
    required this.progressPercent,
    required this.clearingPriceFp8,
    required this.contributorCount,
    required this.lpLockBlocks,
    required this.vestingLockSecs,
    required this.creatorFeeBps,
    required this.builderFeeBps,
    required this.finalized,
    required this.cancelled,
    this.poolId,
    this.hookId,
    this.lpUnlockHeight,
    this.vestingUnlockTimestamp,
    this.contributor,
  });

  final String launchId;
  final String mode;
  final String quoteAsset;
  final String name;
  final String symbol;
  final int decimals;
  final String creator;
  final String status;
  final BigInt totalSupplyAtomic;
  final BigInt saleAllocationAtomic;
  final BigInt lpAllocationAtomic;
  final BigInt softCapAtomic;
  final BigInt hardCapAtomic;
  final BigInt minContributionAtomic;
  final BigInt maxBuyCapAtomic;
  final BigInt totalRaisedAtomic;
  final int progressBps;
  final String progressPercent;
  final BigInt clearingPriceFp8;
  final int contributorCount;
  final int lpLockBlocks;
  final int vestingLockSecs;
  final int creatorFeeBps;
  final int builderFeeBps;
  final bool finalized;
  final bool cancelled;
  final String? poolId;
  final String? hookId;
  final int? lpUnlockHeight;
  final int? vestingUnlockTimestamp;
  final LaunchpadContributorInfo? contributor;

  bool get isInstantCommunity => mode == 'instant_community';
  double get progressFraction => (progressBps / 10000).clamp(0.0, 1.0);

  factory LaunchpadCampaign.fromJson(Map<String, dynamic> json) {
    final inv = json['fair_launch_invariants'] is Map
        ? Map<String, dynamic>.from(json['fair_launch_invariants'] as Map)
        : const <String, dynamic>{};
    final fees = json['fees'] is Map
        ? Map<String, dynamic>.from(json['fees'] as Map)
        : const <String, dynamic>{};
    return LaunchpadCampaign(
      launchId: json['launch_id']?.toString() ?? '',
      mode: json['mode']?.toString() ?? 'custom_fair_auction',
      quoteAsset: json['quote_asset']?.toString() ?? 'tEQX',
      name: json['name']?.toString() ?? '',
      symbol: json['symbol']?.toString() ?? '',
      decimals: _parseInt(json['decimals']) ?? 8,
      creator: json['creator']?.toString() ?? '',
      status: json['status']?.toString() ?? 'ACTIVE',
      totalSupplyAtomic: _parseBigInt(json['total_supply_atomic']),
      saleAllocationAtomic: _parseBigInt(json['sale_allocation_atomic']),
      lpAllocationAtomic: _parseBigInt(json['lp_allocation_atomic']),
      softCapAtomic: _parseBigInt(json['soft_cap_eqx_atomic']),
      hardCapAtomic: _parseBigInt(json['hard_cap_eqx_atomic']),
      minContributionAtomic: _parseBigInt(json['min_contribution_atomic']),
      maxBuyCapAtomic: _parseBigInt(
        json['max_buy_cap_atomic'] ?? json['max_contribution_atomic'],
      ),
      totalRaisedAtomic: _parseBigInt(json['total_raised_atomic']),
      progressBps: _parseInt(json['progress_bps']) ?? 0,
      progressPercent: json['progress_percent']?.toString() ?? '0.00%',
      clearingPriceFp8: _parseBigInt(json['clearing_price_eqx_fp8']),
      contributorCount: _parseInt(json['contributor_count']) ?? 0,
      lpLockBlocks: _parseInt(inv['lp_lock_blocks']) ?? 100,
      vestingLockSecs: _parseInt(inv['vesting_lock_secs']) ?? 2592000,
      creatorFeeBps: _parseInt(fees['creator_fee_bps']) ?? 0,
      builderFeeBps: _parseInt(fees['builder_fee_bps']) ?? 0,
      finalized: json['finalized'] == true,
      cancelled: json['cancelled'] == true,
      poolId: json['pool_id']?.toString(),
      hookId: json['hook_id']?.toString(),
      lpUnlockHeight: _parseInt(json['lp_unlock_height']),
      vestingUnlockTimestamp: _parseInt(json['vesting_unlock_timestamp']),
      contributor: json['contributor'] is Map
          ? LaunchpadContributorInfo.fromJson(
              Map<String, dynamic>.from(json['contributor'] as Map),
            )
          : null,
    );
  }
}

class LaunchpadSnapshot {
  const LaunchpadSnapshot({
    required this.chainId,
    required this.network,
    required this.count,
    required this.activeCount,
    required this.completedCount,
    required this.totalRaisedTeqxAtomic,
    required this.totalRaisedTusdtAtomic,
    required this.launches,
  });

  final int chainId;
  final String network;
  final int count;
  final int activeCount;
  final int completedCount;
  final BigInt totalRaisedTeqxAtomic;
  final BigInt totalRaisedTusdtAtomic;
  final List<LaunchpadCampaign> launches;

  factory LaunchpadSnapshot.fromJson(Map<String, dynamic> json) {
    final list = json['launches'] as List? ?? const [];
    return LaunchpadSnapshot(
      chainId: _parseInt(json['chain_id']) ?? 9333,
      network: json['network']?.toString() ?? 'testnet',
      count: _parseInt(json['count']) ?? list.length,
      activeCount: _parseInt(json['active_count']) ?? 0,
      completedCount: _parseInt(json['completed_count']) ?? 0,
      totalRaisedTeqxAtomic: _parseBigInt(json['total_raised_teqx_atomic']),
      totalRaisedTusdtAtomic: _parseBigInt(json['total_raised_tusdt_atomic']),
      launches: list
          .whereType<Map>()
          .map((e) => LaunchpadCampaign.fromJson(Map<String, dynamic>.from(e)))
          .toList(),
    );
  }
}

class EquinoxLaunchpadService {
  EquinoxLaunchpadService(this.rpc);

  final EquinoxRpcService rpc;

  static BigInt decimalToAtomic(String input) =>
      EquinoxRpcService.parseDecimalEqxToAtomic(input);

  static String formatAtomic(BigInt atomic, {int decimals = 2}) {
    final full = EquinoxRpcService.formatAtomicToEqx(atomic);
    if (decimals >= 8) return full;
    final parts = full.split('.');
    return '${parts[0]}.${parts[1].substring(0, decimals.clamp(0, 8))}';
  }

  Future<LaunchpadSnapshot> getLaunches({String? status}) async {
    final res = await rpc.getLaunches(status: status);
    return LaunchpadSnapshot.fromJson(res);
  }

  Future<LaunchpadCampaign> getLaunchInfo({
    required String launchId,
    String? contributor,
  }) async {
    final res = await rpc.getLaunchInfo(
      launchId: launchId,
      contributor: contributor,
    );
    final raw = res['launch'];
    if (raw is Map) {
      return LaunchpadCampaign.fromJson(Map<String, dynamic>.from(raw));
    }
    throw StateError('Missing launch in eqx_getLaunchInfo response');
  }

  Future<LaunchpadCampaign> createLaunch({
    required String mode,
    required String quoteAsset,
    required String name,
    required String symbol,
    required String creator,
    required BigInt totalSupplyAtomic,
    BigInt? saleAllocationAtomic,
    BigInt? lpAllocationAtomic,
    BigInt? softCapAtomic,
    BigInt? hardCapAtomic,
    BigInt? maxBuyCapAtomic,
    int lpLockBlocks = 100,
    int durationSecs = 86400,
    int? vestingLockSecs,
    int creatorFeeBps = 0,
    int builderFeeBps = 0,
    BigInt? initialEqxLiquidityAtomic,
  }) async {
    final res = await rpc.createLaunch(<String, dynamic>{
      'mode': mode,
      'quote_asset': quoteAsset,
      'name': name.trim(),
      'symbol': symbol.trim().toUpperCase(),
      'creator': creator.trim(),
      'total_supply_atomic': totalSupplyAtomic.toString(),
      if (saleAllocationAtomic != null)
        'sale_allocation_atomic': saleAllocationAtomic.toString(),
      if (lpAllocationAtomic != null)
        'lp_allocation_atomic': lpAllocationAtomic.toString(),
      if (softCapAtomic != null) 'soft_cap_eqx_atomic': softCapAtomic.toString(),
      if (hardCapAtomic != null) 'hard_cap_eqx_atomic': hardCapAtomic.toString(),
      if (maxBuyCapAtomic != null)
        'max_buy_cap_atomic': maxBuyCapAtomic.toString(),
      'lp_lock_blocks': lpLockBlocks,
      'duration_secs': durationSecs,
      if (vestingLockSecs != null) 'vesting_lock_secs': vestingLockSecs,
      'creator_fee_bps': creatorFeeBps,
      'builder_fee_bps': builderFeeBps,
      if (initialEqxLiquidityAtomic != null &&
          initialEqxLiquidityAtomic > BigInt.zero)
        'initial_eqx_liquidity_atomic': initialEqxLiquidityAtomic.toString(),
    });
    final raw = res['launch'];
    if (raw is Map) {
      return LaunchpadCampaign.fromJson(Map<String, dynamic>.from(raw));
    }
    throw StateError('Missing launch in eqx_createLaunch response');
  }

  Future<Map<String, dynamic>> contribute({
    required String launchId,
    required String contributor,
    required BigInt amountAtomic,
  }) =>
      rpc.contributeLaunch(
        launchId: launchId,
        contributor: contributor,
        amountAtomic: amountAtomic,
      );

  Future<LaunchpadCampaign> finalize({
    required String launchId,
    String? tier,
    bool? dynamicEnabled,
  }) async {
    final res = await rpc.finalizeLaunch(
      launchId: launchId,
      tier: tier,
      dynamicEnabled: dynamicEnabled,
    );
    final raw = res['launch'];
    if (raw is Map) {
      return LaunchpadCampaign.fromJson(Map<String, dynamic>.from(raw));
    }
    throw StateError('Missing launch in eqx_finalizeLaunch response');
  }

  Future<Map<String, dynamic>> claimTokens({
    required String launchId,
    required String contributor,
  }) =>
      rpc.claimLaunchTokens(launchId: launchId, contributor: contributor);

  Future<Map<String, dynamic>> refund({
    required String launchId,
    required String contributor,
  }) =>
      rpc.refundLaunchpad(launchId: launchId, contributor: contributor);

  Future<LaunchpadCampaign> cancel({
    required String launchId,
    required String creator,
  }) async {
    final res = await rpc.cancelFairLaunch(launchId: launchId, creator: creator);
    final raw = res['launch'];
    if (raw is Map) {
      return LaunchpadCampaign.fromJson(Map<String, dynamic>.from(raw));
    }
    throw StateError('Missing launch in eqx_cancelFairLaunch response');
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
