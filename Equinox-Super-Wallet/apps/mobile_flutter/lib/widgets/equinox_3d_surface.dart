import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../theme/equinox_design_tokens.dart';

/// Architectural elevated glass bento card backed by [EquinoxDesignTokens].
///
/// Replaces flat neon borders with a diagonal glass surface, top-lit specular
/// rim lighting ([EquinoxSpecularBorder]), and double-layer spatial depth
/// shadows. Uses finite implicit animations only (safe for `pumpAndSettle`).
class ArchitecturalGlassCard extends StatefulWidget {
  const ArchitecturalGlassCard({
    super.key,
    required this.child,
    this.padding,
    this.radius,
    this.active = false,
    this.highElevation = false,
    this.onTap,
    this.backgroundTint,
  });

  final Widget child;
  final EdgeInsetsGeometry? padding;
  final double? radius;
  final bool active;
  final bool highElevation;
  final VoidCallback? onTap;
  final Color? backgroundTint;

  @override
  State<ArchitecturalGlassCard> createState() => _ArchitecturalGlassCardState();
}

class _ArchitecturalGlassCardState extends State<ArchitecturalGlassCard> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final tokens = context.eqxTokens;
    final layout = context.eqxLayout;
    final effectiveRadius = math.max(0.0, widget.radius ?? layout.cardRadius);
    final borderRadius = BorderRadius.all(Radius.circular(effectiveRadius));

    final baseDecoration = tokens.bentoCardDecoration(
      radius: effectiveRadius,
      hovered: _hovered,
      active: widget.active,
      highElevation: widget.highElevation,
    );

    final diagonalGlass = LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: <Color>[
        widget.backgroundTint != null
            ? Color.lerp(
                _hovered ? tokens.bgSurfaceRaised : tokens.bgSurfaceElevated,
                widget.backgroundTint!,
                0.08,
              )!
            : (_hovered ? tokens.bgSurfaceRaised : tokens.bgSurfaceElevated),
        tokens.bgSurface,
        tokens.bgCanvas.withValues(alpha: 0.96),
      ],
      stops: const <double>[0.0, 0.55, 1.0],
    );

    final specularBorder = baseDecoration.border;
    final specularWidth = specularBorder is EquinoxSpecularBorder
        ? specularBorder.width
        : tokens.borderWidthHairline;

    // Keep only standard `Border` inside AnimatedContainer so Flutter's
    // BoxBorder.lerp never hits the Border/BorderDirectional assertion during
    // theme transitions, while painting the specular gradient rim in foreground.
    final animatedDecoration = BoxDecoration(
      gradient: diagonalGlass,
      borderRadius: borderRadius,
      border: Border.all(color: Colors.transparent, width: specularWidth),
      boxShadow: baseDecoration.boxShadow,
    );

    final animatedContainer = AnimatedContainer(
      duration: EquinoxMotion.fast,
      curve: EquinoxMotion.architectural,
      padding: widget.padding ?? EdgeInsets.all(layout.cardPadding),
      decoration: animatedDecoration,
      child: widget.child,
    );

    final cardBody = specularBorder != null
        ? CustomPaint(
            foregroundPainter: _SpecularBorderForegroundPainter(
              border: specularBorder,
              borderRadius: borderRadius,
            ),
            child: animatedContainer,
          )
        : animatedContainer;

    if (widget.onTap == null) {
      return MouseRegion(
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: cardBody,
      );
    }

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: Material(
        color: Colors.transparent,
        borderRadius: borderRadius,
        child: InkWell(
          onTap: widget.onTap,
          borderRadius: borderRadius,
          splashColor: tokens.accentPrimary.withValues(alpha: 0.10),
          highlightColor: tokens.accentPrimary.withValues(alpha: 0.05),
          child: cardBody,
        ),
      ),
    );
  }
}

class _SpecularBorderForegroundPainter extends CustomPainter {
  const _SpecularBorderForegroundPainter({
    required this.border,
    required this.borderRadius,
  });

  final BoxBorder border;
  final BorderRadius borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    border.paint(
      canvas,
      Offset.zero & size,
      textDirection: TextDirection.ltr,
      borderRadius: borderRadius,
    );
  }

  @override
  bool shouldRepaint(covariant _SpecularBorderForegroundPainter oldDelegate) =>
      oldDelegate.border != border || oldDelegate.borderRadius != borderRadius;
}

/// Interactive 3D perspective tilt card with pointer-following specular glare.
///
/// Uses [Matrix4] perspective (`setEntry(3, 2, 0.0012)`) driven by pointer
/// coordinates inside [MouseRegion], with finite [TweenAnimationBuilder]
/// smoothing (no `AnimationController.repeat`, safe for widget tests).
class Interactive3DTiltCard extends StatefulWidget {
  const Interactive3DTiltCard({
    super.key,
    required this.child,
    this.radius = EquinoxRadii.bentoMd,
    this.maxTiltRadians = 0.055,
    this.padding,
  });

  final Widget child;
  final double radius;
  final double maxTiltRadians;
  final EdgeInsetsGeometry? padding;

  @override
  State<Interactive3DTiltCard> createState() => _Interactive3DTiltCardState();
}

class _Interactive3DTiltCardState extends State<Interactive3DTiltCard> {
  Offset _pointerNorm = Offset.zero;
  bool _hovered = false;

  void _updatePointer(Offset localPosition) {
    final renderBox = context.findRenderObject() as RenderBox?;
    final size = renderBox?.size ?? Size.zero;
    if (size.width <= 0 || size.height <= 0) return;
    final nx = ((localPosition.dx / size.width) * 2.0 - 1.0).clamp(-1.0, 1.0);
    final ny = ((localPosition.dy / size.height) * 2.0 - 1.0).clamp(-1.0, 1.0);
    final next = Offset(nx, ny);
    if ((next - _pointerNorm).distanceSquared > 0.0004 || !_hovered) {
      setState(() {
        _hovered = true;
        _pointerNorm = next;
      });
    }
  }

  void _resetPointer() {
    if (_hovered || _pointerNorm != Offset.zero) {
      setState(() {
        _hovered = false;
        _pointerNorm = Offset.zero;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final tokens = context.eqxTokens;
    final safeRadius = math.max(0.0, widget.radius);
    final borderRadius = BorderRadius.all(Radius.circular(safeRadius));

    return MouseRegion(
      onEnter: (event) => _updatePointer(event.localPosition),
      onHover: (event) => _updatePointer(event.localPosition),
      onExit: (_) => _resetPointer(),
      child: TweenAnimationBuilder<Offset>(
        tween: Tween<Offset>(end: _pointerNorm),
        duration: EquinoxMotion.fast,
        curve: EquinoxMotion.architectural,
        builder: (context, tilt, child) {
          final rotateX = -tilt.dy * widget.maxTiltRadians;
          final rotateY = tilt.dx * widget.maxTiltRadians;
          final transform = Matrix4.identity()
            ..setEntry(3, 2, 0.0012)
            ..rotateX(rotateX)
            ..rotateY(rotateY);

          return Transform(
            alignment: Alignment.center,
            transform: transform,
            child: Container(
              decoration: tokens.bentoCardDecoration(
                radius: safeRadius,
                hovered: _hovered,
                highElevation: true,
              ),
              child: ClipRRect(
                borderRadius: borderRadius,
                child: Stack(
                  children: <Widget>[
                    // Subtle top-left architectural sheen across the vault
                    Positioned.fill(
                      child: IgnorePointer(
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            gradient: tokens.gradientHeroSheen,
                          ),
                        ),
                      ),
                    ),
                    // Pointer-following soft specular glare
                    Positioned.fill(
                      child: IgnorePointer(
                        child: AnimatedOpacity(
                          opacity: _hovered ? 1.0 : 0.45,
                          duration: EquinoxMotion.fast,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              gradient: RadialGradient(
                                center: Alignment(tilt.dx, tilt.dy),
                                radius: _hovered ? 0.95 : 1.25,
                                colors: <Color>[
                                  tokens.borderSpecularTop.withValues(
                                    alpha: _hovered ? 0.22 : 0.10,
                                  ),
                                  tokens.accentPrimary.withValues(
                                    alpha: _hovered ? 0.10 : 0.04,
                                  ),
                                  Colors.transparent,
                                ],
                                stops: const <double>[0.0, 0.38, 1.0],
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                    if (widget.padding != null)
                      Padding(padding: widget.padding!, child: child)
                    else
                      child!,
                  ],
                ),
              ),
            ),
          );
        },
        child: widget.child,
      ),
    );
  }
}

/// Geometric 3D isometric crystal & metallic EQX vault sculpture painted via
/// [CustomPainter], with distinct directional light-shaded faces and a soft
/// radial core glow harmonized to the active [EquinoxDesignTokens] skin.
class Isometric3DVaultSculpture extends StatelessWidget {
  const Isometric3DVaultSculpture({
    super.key,
    this.size = 112,
  });

  final double size;

  @override
  Widget build(BuildContext context) {
    final tokens = context.eqxTokens;
    return RepaintBoundary(
      child: SizedBox(
        width: size,
        height: size,
        child: CustomPaint(
          painter: _IsometricVaultPainter(tokens: tokens),
        ),
      ),
    );
  }
}

class _IsometricVaultPainter extends CustomPainter {
  const _IsometricVaultPainter({required this.tokens});

  final EquinoxDesignTokens tokens;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || size.width <= 1 || size.height <= 1) return;
    final w = size.width;
    final h = size.height;
    final center = Offset(w * 0.5, h * 0.5);
    final radius = math.min(w, h) * 0.41;
    if (radius <= 0.5) return;

    // 1. Soft atmospheric core glow behind the vault prism
    final glowRect = Rect.fromCircle(center: center, radius: radius * 1.28);
    canvas.drawCircle(
      center,
      radius * 1.28,
      Paint()
        ..shader = RadialGradient(
          colors: <Color>[
            tokens.accentPrimary.withValues(alpha: 0.24),
            tokens.accentSecondary.withValues(alpha: 0.08),
            Colors.transparent,
          ],
          stops: const <double>[0.0, 0.52, 1.0],
        ).createShader(glowRect),
    );

    // Isometric cube/vault vertices around center
    final dx = radius * 0.866; // cos(30 deg)
    final dy = radius * 0.5; // sin(30 deg)

    final topApex = Offset(center.dx, center.dy - radius);
    final topRight = Offset(center.dx + dx, center.dy - dy);
    final topLeft = Offset(center.dx - dx, center.dy - dy);
    final innerJunction = Offset(center.dx, center.dy);
    final bottomRight = Offset(center.dx + dx, center.dy + dy);
    final bottomLeft = Offset(center.dx - dx, center.dy + dy);
    final bottomApex = Offset(center.dx, center.dy + radius);

    // 2. Top illuminated architectural face
    final topFace = Path()
      ..moveTo(topApex.dx, topApex.dy)
      ..lineTo(topRight.dx, topRight.dy)
      ..lineTo(innerJunction.dx, innerJunction.dy)
      ..lineTo(topLeft.dx, topLeft.dy)
      ..close();

    final topColorStart =
        Color.lerp(tokens.bgSurfaceRaised, tokens.accentSecondary, 0.26)!;
    final topColorEnd =
        Color.lerp(tokens.bgSurfaceElevated, tokens.accentPrimary, 0.14)!;
    canvas.drawPath(
      topFace,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: <Color>[topColorStart, topColorEnd],
        ).createShader(topFace.getBounds()),
    );

    // 3. Left mid-tone metallic face
    final leftFace = Path()
      ..moveTo(topLeft.dx, topLeft.dy)
      ..lineTo(innerJunction.dx, innerJunction.dy)
      ..lineTo(bottomApex.dx, bottomApex.dy)
      ..lineTo(bottomLeft.dx, bottomLeft.dy)
      ..close();

    final leftColorStart =
        Color.lerp(tokens.bgSurfaceElevated, tokens.accentPrimary, 0.15)!;
    final leftColorEnd = tokens.bgSurface;
    canvas.drawPath(
      leftFace,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[leftColorStart, leftColorEnd],
        ).createShader(leftFace.getBounds()),
    );

    // 4. Right deep shadow face
    final rightFace = Path()
      ..moveTo(innerJunction.dx, innerJunction.dy)
      ..lineTo(topRight.dx, topRight.dy)
      ..lineTo(bottomRight.dx, bottomRight.dy)
      ..lineTo(bottomApex.dx, bottomApex.dy)
      ..close();

    final rightColorStart = tokens.bgSurface;
    final rightColorEnd = Color.lerp(tokens.bgCanvas, tokens.shadowAmbient, 0.45)!;
    canvas.drawPath(
      rightFace,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[rightColorStart, rightColorEnd],
        ).createShader(rightFace.getBounds()),
    );

    // 5. Recessed inner metallic vault bezel + luminous EQX core crystal
    final coreRadius = radius * 0.46;
    final coreTop = Offset(center.dx, center.dy - coreRadius * 0.92);
    final coreRight = Offset(center.dx + coreRadius * 0.78, center.dy);
    final coreLeft = Offset(center.dx - coreRadius * 0.78, center.dy);
    final coreBottom = Offset(center.dx, center.dy + coreRadius * 0.92);

    // Crystal left bright facet
    final crystalLeft = Path()
      ..moveTo(coreTop.dx, coreTop.dy)
      ..lineTo(center.dx, center.dy)
      ..lineTo(coreBottom.dx, coreBottom.dy)
      ..lineTo(coreLeft.dx, coreLeft.dy)
      ..close();
    canvas.drawPath(
      crystalLeft,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: <Color>[
            Color.lerp(tokens.accentPrimary, Colors.white, 0.25)!,
            tokens.accentPrimary,
          ],
        ).createShader(crystalLeft.getBounds()),
    );

    // Crystal right shaded facet
    final crystalRight = Path()
      ..moveTo(coreTop.dx, coreTop.dy)
      ..lineTo(coreRight.dx, coreRight.dy)
      ..lineTo(coreBottom.dx, coreBottom.dy)
      ..lineTo(center.dx, center.dy)
      ..close();
    canvas.drawPath(
      crystalRight,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: <Color>[
            tokens.accentPrimary,
            tokens.accentPrimaryEnd.withValues(alpha: 0.85),
          ],
        ).createShader(crystalRight.getBounds()),
    );

    // Subtle specular crest line on crystal spine
    canvas.drawLine(
      coreTop,
      coreBottom,
      Paint()
        ..color = Colors.white.withValues(alpha: 0.48)
        ..strokeWidth = 1.0,
    );

    // 6. Outer architectural edge wireframe & top-lit specular ridge
    final outlinePaint = Paint()
      ..color = tokens.borderHairline.withValues(alpha: 0.9)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.0
      ..strokeJoin = StrokeJoin.round;

    final outerHex = Path()
      ..moveTo(topApex.dx, topApex.dy)
      ..lineTo(topRight.dx, topRight.dy)
      ..lineTo(bottomRight.dx, bottomRight.dy)
      ..lineTo(bottomApex.dx, bottomApex.dy)
      ..lineTo(bottomLeft.dx, bottomLeft.dy)
      ..lineTo(topLeft.dx, topLeft.dy)
      ..close();
    canvas.drawPath(outerHex, outlinePaint);

    // Top-lit specular crest ridges
    final specularRidgePaint = Paint()
      ..color = tokens.borderSpecularTop.withValues(alpha: 0.78)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.15
      ..strokeCap = StrokeCap.round;
    canvas.drawLine(topLeft, topApex, specularRidgePaint);
    canvas.drawLine(topApex, topRight, specularRidgePaint);
    canvas.drawLine(topLeft, innerJunction, specularRidgePaint);
    canvas.drawLine(topRight, innerJunction, specularRidgePaint);
    canvas.drawLine(
      innerJunction,
      bottomApex,
      Paint()
        ..color = tokens.accentPrimary.withValues(alpha: 0.45)
        ..strokeWidth = 1.0,
    );
  }

  @override
  bool shouldRepaint(covariant _IsometricVaultPainter oldDelegate) =>
      oldDelegate.tokens != tokens;
}

/// Tactile 3D beveled action tile for quick wallet operations
/// (`Send`, `Buy`, `Receive`, `Pay`, `Gasless`).
///
/// Provides subtle hover lift and press depression without mutating layout
/// geometry, and avoids infinite animations so widget tests settle cleanly.
class Spatial3DActionTile extends StatefulWidget {
  const Spatial3DActionTile({
    super.key,
    required this.icon,
    required this.label,
    required this.accent,
    this.onTap,
    this.highlight = false,
  });

  final IconData icon;
  final String label;
  final Color accent;
  final VoidCallback? onTap;
  final bool highlight;

  @override
  State<Spatial3DActionTile> createState() => _Spatial3DActionTileState();
}

class _Spatial3DActionTileState extends State<Spatial3DActionTile> {
  bool _hovered = false;
  bool _pressed = false;

  @override
  Widget build(BuildContext context) {
    final tokens = context.eqxTokens;
    final layout = context.eqxLayout;
    final isCompact =
        layout.platformClass == EquinoxPlatformClass.extensionPopup;
    final radius = EquinoxRadii.bentoSm;
    final borderRadius = BorderRadius.all(Radius.circular(radius));

    final effectiveAccent = widget.highlight ? tokens.accentPrimary : widget.accent;
    final offsetY = _pressed ? 1.5 : (_hovered ? -2.0 : 0.0);

    final rimGradient = widget.highlight || _hovered
        ? LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: <Color>[
              effectiveAccent.withValues(alpha: _hovered ? 0.65 : 0.45),
              tokens.borderHairline,
            ],
          )
        : tokens.gradientSpecularRim;

    final bevelSurface = LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: _pressed
          ? <Color>[tokens.bgSurface, tokens.bgSurfaceElevated]
          : <Color>[
              _hovered ? tokens.bgSurfaceRaised : tokens.bgSurfaceElevated,
              tokens.bgSurface,
              tokens.bgCanvas,
            ],
    );

    return Semantics(
      button: true,
      label: widget.label,
      child: MouseRegion(
        cursor: widget.onTap != null
            ? SystemMouseCursors.click
            : SystemMouseCursors.basic,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() {
          _hovered = false;
          _pressed = false;
        }),
        child: AnimatedContainer(
          duration: EquinoxMotion.instant,
          curve: EquinoxMotion.architectural,
          transform: Matrix4.translationValues(0, offsetY, 0),
          child: Material(
            color: Colors.transparent,
            borderRadius: borderRadius,
            child: InkWell(
              onTap: widget.onTap,
              onHighlightChanged: widget.onTap == null
                  ? null
                  : (highlighted) => setState(() => _pressed = highlighted),
              borderRadius: borderRadius,
              splashColor: effectiveAccent.withValues(alpha: 0.14),
              highlightColor: effectiveAccent.withValues(alpha: 0.06),
              child: AnimatedScale(
                  scale: _pressed ? 0.965 : 1.0,
                  duration: EquinoxMotion.instant,
                  curve: EquinoxMotion.architectural,
                  child: Container(
                    padding: EdgeInsets.symmetric(
                      vertical: isCompact ? 10 : 12,
                      horizontal: isCompact ? 4 : 6,
                    ),
                    decoration: BoxDecoration(
                      gradient: bevelSurface,
                      borderRadius: borderRadius,
                      border: EquinoxSpecularBorder(
                        gradient: rimGradient,
                        width: widget.highlight
                            ? 1.15
                            : tokens.borderWidthHairline,
                      ),
                      boxShadow: _pressed
                          ? tokens.elevationLow
                          : <BoxShadow>[
                              ...tokens.elevationMedium,
                              if (widget.highlight || _hovered)
                                BoxShadow(
                                  color:
                                      effectiveAccent.withValues(alpha: 0.14),
                                  blurRadius: 14,
                                  offset: const Offset(0, 4),
                                ),
                            ],
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        Container(
                          width: isCompact ? 30 : 34,
                          height: isCompact ? 30 : 34,
                          decoration: BoxDecoration(
                            gradient: LinearGradient(
                              begin: Alignment.topLeft,
                              end: Alignment.bottomRight,
                              colors: <Color>[
                                effectiveAccent.withValues(
                                  alpha: widget.highlight ? 0.28 : 0.18,
                                ),
                                tokens.bgInputWell,
                              ],
                            ),
                            borderRadius: const BorderRadius.all(
                              Radius.circular(10),
                            ),
                            border: EquinoxSpecularBorder(
                              gradient: LinearGradient(
                                begin: Alignment.topCenter,
                                end: Alignment.bottomCenter,
                                colors: <Color>[
                                  effectiveAccent.withValues(alpha: 0.45),
                                  effectiveAccent.withValues(alpha: 0.12),
                                ],
                              ),
                              width: 0.9,
                            ),
                            boxShadow: <BoxShadow>[
                              BoxShadow(
                                color: effectiveAccent.withValues(
                                  alpha: _hovered ? 0.26 : 0.12,
                                ),
                                blurRadius: 8,
                                offset: const Offset(0, 2),
                              ),
                            ],
                          ),
                          child: Icon(
                            widget.icon,
                            color: effectiveAccent,
                            size: isCompact ? 16 : 18,
                          ),
                        ),
                        SizedBox(height: isCompact ? 5 : 7),
                        Text(
                          widget.label,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: tokens.typography.caption.copyWith(
                            color: (widget.highlight || _hovered)
                                ? tokens.textPrimary
                                : tokens.textSecondary,
                            fontSize: isCompact ? 10.5 : 11,
                            fontWeight: FontWeight.w700,
                            letterSpacing: 0.1,
                          ),
                        ),
                      ],
                    ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
