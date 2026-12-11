import 'dart:typed_data';
import 'package:crypto/crypto.dart';

/// Pure-Dart RFC 8032 Ed25519 deterministic signer (SHA-512 + Curve25519 Edwards arithmetic).
/// Used so Equinox Mobile Flutter signs canonical L1 & token RPC payloads identically to Rust `ed25519-dalek`.
class EquinoxEd25519 {
  static final BigInt _p = (BigInt.one << 255) - BigInt.from(19);
  static final BigInt _l = (BigInt.one << 252) +
      BigInt.parse('27742317777372353535851937790883648493');
  static final BigInt _d =
      BigInt.parse('37095705934669439343138083508754565189542113879843219016388785533085940283555');
  static final BigInt _two = BigInt.from(2);
  static final BigInt _bx =
      BigInt.parse('15112221349535400772501151409588531511454012693041857206046113283949847762202');
  static final BigInt _by =
      BigInt.parse('46316835694926478169428394003475163141307993866256225615783033603165251855960');

  static BigInt _modP(BigInt x) {
    final r = x % _p;
    return r < BigInt.zero ? r + _p : r;
  }

  static BigInt _invP(BigInt x) => _modP(x).modPow(_p - _two, _p);

  static _ExtPoint _pointAdd(_ExtPoint p, _ExtPoint q) {
    final a = _modP((p.y - p.x) * (q.y - q.x));
    final b = _modP((p.y + p.x) * (q.y + q.x));
    final c = _modP(_two * p.t * q.t * _d);
    final d = _modP(_two * p.z * q.z);
    final e = _modP(b - a);
    final f = _modP(d - c);
    final g = _modP(d + c);
    final h = _modP(b + a);
    return _ExtPoint(
      _modP(e * f),
      _modP(g * h),
      _modP(f * g),
      _modP(e * h),
    );
  }

  static _ExtPoint _scalarMultBase(BigInt s) {
    var result = _ExtPoint(BigInt.zero, BigInt.one, BigInt.one, BigInt.zero);
    var addend = _ExtPoint(_bx, _by, BigInt.one, _modP(_bx * _by));
    var k = s;
    while (k > BigInt.zero) {
      if (k.isOdd) {
        result = _pointAdd(result, addend);
      }
      addend = _pointAdd(addend, addend);
      k >>= 1;
    }
    return result;
  }

  static Uint8List _encodePoint(_ExtPoint pt) {
    final zInv = _invP(pt.z);
    final x = _modP(pt.x * zInv);
    final y = _modP(pt.y * zInv);
    final out = _bigIntToLeBytes(y, 32);
    if (x.isOdd) {
      out[31] |= 0x80;
    }
    return out;
  }

  static BigInt _leBytesToBigInt(List<int> bytes) {
    var result = BigInt.zero;
    for (var i = bytes.length - 1; i >= 0; i--) {
      result = (result << 8) | BigInt.from(bytes[i] & 0xff);
    }
    return result;
  }

  static Uint8List _bigIntToLeBytes(BigInt val, int length) {
    final out = Uint8List(length);
    var v = val;
    for (var i = 0; i < length; i++) {
      out[i] = (v & BigInt.from(0xff)).toInt();
      v >>= 8;
    }
    return out;
  }

  static Uint8List _clampScalar(List<int> first32) {
    final s = Uint8List.fromList(first32.sublist(0, 32));
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
    return s;
  }

  /// Derives the 32-byte compressed Ed25519 public key from a 32-byte seed.
  static Uint8List publicKeyFromSeed(Uint8List seed32) {
    if (seed32.length != 32) {
      throw ArgumentError.value(seed32.length, 'seed32', 'Must be 32 bytes');
    }
    final h = sha512.convert(seed32).bytes;
    final a = _leBytesToBigInt(_clampScalar(h));
    return _encodePoint(_scalarMultBase(a));
  }

  /// Signs `message` deterministically according to RFC 8032 Ed25519 using `seed32`.
  static Uint8List sign(Uint8List seed32, List<int> message) {
    if (seed32.length != 32) {
      throw ArgumentError.value(seed32.length, 'seed32', 'Must be 32 bytes');
    }
    final h = sha512.convert(seed32).bytes;
    final a = _leBytesToBigInt(_clampScalar(h));
    final prefix = h.sublist(32, 64);
    final pubBytes = _encodePoint(_scalarMultBase(a));

    final rDigest = sha512.convert(<int>[...prefix, ...message]).bytes;
    final r = _leBytesToBigInt(rDigest) % _l;
    final rEncoded = _encodePoint(_scalarMultBase(r));

    final kDigest =
        sha512.convert(<int>[...rEncoded, ...pubBytes, ...message]).bytes;
    final k = _leBytesToBigInt(kDigest) % _l;
    final sVal = (r + (k * a)) % _l;
    final sEncoded = _bigIntToLeBytes(sVal, 32);

    return Uint8List.fromList(<int>[...rEncoded, ...sEncoded]);
  }
}

class _ExtPoint {
  final BigInt x;
  final BigInt y;
  final BigInt z;
  final BigInt t;

  const _ExtPoint(this.x, this.y, this.z, this.t);
}
