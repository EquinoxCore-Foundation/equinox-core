import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';

import 'canonical_asset_registry.dart';
import 'equinox_intent_service.dart';
import 'eqx_ed25519.dart';

/// Price impact severity bands per DEX safety thresholds:
/// - `normal`: `<= 3.0%`
/// - `warning`: `> 3.0%` and `<= 5.0%` (yellow)
/// - `critical`: `> 5.0%` (red)
enum PriceImpactSeverity {
  normal,
  warning,
  critical,
}

@immutable
class SwapValidationResult {
  const SwapValidationResult({
    required this.isValid,
    required this.isSameTokenPair,
    this.errorMessage,
  });

  final bool isValid;
  final bool isSameTokenPair;
  final String? errorMessage;
}

@immutable
class DeFiSwapAuthPreview {
  const DeFiSwapAuthPreview({
    required this.domain,
    required this.canonicalPayload,
    required this.payloadSha256Hex,
    required this.signatureHex,
    required this.signerPubKeyHex,
    required this.signerAddress,
    required this.isSignedWithVaultKey,
  });

  final String domain;
  final String canonicalPayload;
  final String payloadSha256Hex;
  final String signatureHex;
  final String signerPubKeyHex;
  final String signerAddress;
  final bool isSignedWithVaultKey;

  String get shortSignature {
    if (signatureHex.length <= 24) return signatureHex;
    return '${signatureHex.substring(0, 12)}…${signatureHex.substring(signatureHex.length - 12)}';
  }
}

/// Pure Dart swap validation, slippage/min-received math, price impact grading,
/// and `EQX_DEFI_AUTH_V1` Ed25519 payload signing/preview service.
class SwapValidationService {
  SwapValidationService._();

  static const String defiAuthDomain = 'EQX_DEFI_AUTH_V1';
  static const double autoSlippagePct = 0.5;
  static const double minSlippagePct = 0.05;
  static const double maxSlippagePct = 50.0;

  /// Returns `true` when [fromSymbol] and [toSymbol] represent the same token
  /// (including canonical Testnet `tEQX`/`EQX` or `tUSDT`/`USDT` aliases).
  static bool isSameTokenPair(String fromSymbol, String toSymbol) {
    final a = fromSymbol.trim().toUpperCase();
    final b = toSymbol.trim().toUpperCase();
    if (a.isEmpty || b.isEmpty) return false;
    if (a == b) return true;

    final canonA = EquinoxParsedIntent.canonicalPoolSymbol(a);
    final canonB = EquinoxParsedIntent.canonicalPoolSymbol(b);
    if (canonA == canonB) return true;

    final specA = CanonicalAssetRegistry.resolve(symbol: a);
    final specB = CanonicalAssetRegistry.resolve(symbol: b);
    return specA.id == specB.id && a == b;
  }

  /// Validates swap pair, amount, slippage, and optional available balance.
  static SwapValidationResult validateSwap({
    required String fromSymbol,
    required String toSymbol,
    required String amountText,
    required double slippagePct,
    double? availableBalance,
  }) {
    if (isSameTokenPair(fromSymbol, toSymbol)) {
      return SwapValidationResult(
        isValid: false,
        isSameTokenPair: true,
        errorMessage:
            'Same-token pair ($fromSymbol / $toSymbol) is blocked. Select two different tokens.',
      );
    }

    final amount = double.tryParse(amountText.trim());
    if (amount == null || !amount.isFinite || amount <= 0) {
      return const SwapValidationResult(
        isValid: false,
        isSameTokenPair: false,
        errorMessage: 'Enter a valid swap amount greater than 0.',
      );
    }

    if (!slippagePct.isFinite ||
        slippagePct < minSlippagePct ||
        slippagePct > maxSlippagePct) {
      return const SwapValidationResult(
        isValid: false,
        isSameTokenPair: false,
        errorMessage: 'Slippage tolerance must be between 0.05% and 50.0%.',
      );
    }

    if (availableBalance != null &&
        availableBalance.isFinite &&
        amount > availableBalance + 1e-12) {
      return SwapValidationResult(
        isValid: false,
        isSameTokenPair: false,
        errorMessage:
            'Insufficient $fromSymbol balance (available: ${availableBalance.toStringAsFixed(6)}).',
      );
    }

    return const SwapValidationResult(
      isValid: true,
      isSameTokenPair: false,
    );
  }

  /// Computes minimum output guaranteed after [slippagePct].
  static double computeMinimumReceived(
    double estimatedOutput,
    double slippagePct,
  ) {
    if (!estimatedOutput.isFinite || estimatedOutput <= 0) return 0.0;
    final clampedSlip = slippagePct.clamp(0.0, 99.9);
    return estimatedOutput * (1.0 - (clampedSlip / 100.0));
  }

  /// Classifies price impact percentage into normal / warning (>3%) / critical (>5%).
  static PriceImpactSeverity classifyPriceImpact(double priceImpactPct) {
    final pct = priceImpactPct.abs();
    if (pct > 5.0) return PriceImpactSeverity.critical;
    if (pct > 3.0) return PriceImpactSeverity.warning;
    return PriceImpactSeverity.normal;
  }

  /// Builds canonical `EQX_DEFI_AUTH_V1` authorization payload and signs it
  /// deterministically with Ed25519 when [signingSeed32] is provided.
  static DeFiSwapAuthPreview buildDefiAuthPreview({
    required int chainId,
    required String fromSymbol,
    required String toSymbol,
    required double amountIn,
    required double minOutput,
    required double slippagePct,
    required String hookId,
    required String signerAddress,
    int nonce = 1,
    int? expiryUnix,
    Uint8List? signingSeed32,
  }) {
    final slippageBps = (slippagePct * 100).round();
    final effectiveExpiry = expiryUnix ?? 1893456000;
    final canonicalPayload = '$defiAuthDomain|'
        'chain=$chainId|'
        'from=${fromSymbol.trim().toUpperCase()}|'
        'to=${toSymbol.trim().toUpperCase()}|'
        'amountIn=${amountIn.toStringAsFixed(8)}|'
        'minOut=${minOutput.toStringAsFixed(8)}|'
        'slippageBps=$slippageBps|'
        'hook=${hookId.trim()}|'
        'nonce=$nonce|'
        'expiry=$effectiveExpiry';

    final msgBytes = Uint8List.fromList(utf8.encode(canonicalPayload));
    final digestBytes = sha256.convert(msgBytes).bytes;
    final digestHex = _toHex(digestBytes);

    if (signingSeed32 != null && signingSeed32.length == 32) {
      final pubKey = EquinoxEd25519.publicKeyFromSeed(signingSeed32);
      final sig = EquinoxEd25519.sign(signingSeed32, msgBytes);
      return DeFiSwapAuthPreview(
        domain: defiAuthDomain,
        canonicalPayload: canonicalPayload,
        payloadSha256Hex: digestHex,
        signatureHex: _toHex(sig),
        signerPubKeyHex: _toHex(pubKey),
        signerAddress: signerAddress,
        isSignedWithVaultKey: true,
      );
    }

    return DeFiSwapAuthPreview(
      domain: defiAuthDomain,
      canonicalPayload: canonicalPayload,
      payloadSha256Hex: digestHex,
      signatureHex: 'preview_$digestHex',
      signerPubKeyHex: '',
      signerAddress: signerAddress.isEmpty ? 'Vault Locked (Preview)' : signerAddress,
      isSignedWithVaultKey: false,
    );
  }

  /// Verifies an `EQX_DEFI_AUTH_V1` Ed25519 signature.
  static bool verifyDefiAuthSignature(DeFiSwapAuthPreview preview) {
    if (!preview.isSignedWithVaultKey ||
        preview.signerPubKeyHex.length != 64 ||
        preview.signatureHex.length != 128) {
      return false;
    }
    final pubKey = _fromHex(preview.signerPubKeyHex);
    final sig = _fromHex(preview.signatureHex);
    final msg = Uint8List.fromList(utf8.encode(preview.canonicalPayload));
    return EquinoxEd25519.verify(pubKey, msg, sig);
  }

  static String _toHex(List<int> bytes) =>
      bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

  static Uint8List _fromHex(String hex) {
    final clean = hex.trim();
    final out = Uint8List(clean.length ~/ 2);
    for (var i = 0; i < out.length; i++) {
      out[i] = int.parse(clean.substring(i * 2, i * 2 + 2), radix: 16);
    }
    return out;
  }
}
