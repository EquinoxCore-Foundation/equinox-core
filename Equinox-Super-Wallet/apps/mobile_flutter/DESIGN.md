# Equinox Super Wallet — Design System (`DESIGN.md`)

> **Aesthetic Direction:** 3D Architectural & Spatial Luxury  
> **Architecture:** Three-Layer Design Tokens (`Primitive → Semantic → Component`)  
> **Target Surfaces:** Desktop (Windows / macOS / Linux), Android (Mobile), Chrome Extension (`380×600` Popup)  
> **Implementation Source of Truth:** [`lib/theme/equinox_design_tokens.dart`](lib/theme/equinox_design_tokens.dart)

---

## 1. Visual Philosophy & Multi-Platform Ergonomics

Equinox Super Wallet treats non-custodial asset management and institutional DEX execution as **precision physical architecture in low-light space**. Rather than flat dark cards or noisy neon gradients, depth is built from four coordinated cues:

1. **Luminance-Stepped Glass Surfaces:** Elevated bento planes step cleanly upward from deep obsidian/charcoal/OLED voids without sacrificing contrast.
2. **Top-Lit Specular Rim Lighting:** Architectural cards catch an overhead directional light along their top edge (`1px` specular rim or top-to-bottom border sheen), grounding surfaces in 3D space.
3. **Double-Layer Architectural Shadows:** Every elevated container pairs a tight contact shadow (anchoring geometry) with a wide diffused depth shadow (tinted deep bronze on Gold, abyssal obsidian on Obsidian, or subtle rim separation on OLED).
4. **Cross-Platform Bento Geometry (`16px / 20px / 24px`):**
   - **Chrome Extension (`380×600` Popup):** Compact Bento (`16px` card radius, `12px` outer padding, `8px` bento gap, `tabularFigures` enforced so balances and gas quotes never shift horizontally).
   - **Android (Mobile):** Touch-First Bento (`20px` card radius, `16px` screen gutter, `12px` bento gap, `≥48dp` interactive hit targets, safe-area aware sticky bars).
   - **Desktop (≥900px):** Spatial Workstation (`24px` hero bento radius / `20px` secondary cards, `24px` outer padding, `16px` bento gap, subtle hover lift `-1.5px` + rim illumination).

---

## 2. Theme Skins Overview

| Skin | ID | Role | Canvas | Elevated Glass | Primary Accent | Rim & Depth Signature |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Obsidian** *(Default)* | `obsidian` | Institutional Spatial Dark | `#07090E` | `#111622` | Emerald `#00E599` + Titanium `#B8C4D4` | Top-lit cool titanium specular rim (`14%` top → `4%` bottom) + abyssal double shadow |
| **Gold** | `gold` | Private Vault VIP | `#0A0908` | `#15120F` | Brushed Champagne Gold `#E5C17B` | Warm champagne specular rim (`26%` gold top) + **Deep Bronze** ambient shadow (`#2E1E0E` / `#5C3D1E`) |
| **OLED** | `oled` | Pure Battery & Stealth | `#000000` | `#080A0F` | Platinum Silver `#E2E8F0` + Ice Cyan `#38BDF8` | Ultra-crisp **Silver/Platinum hairline rim** (`0.75px–1.0px`, `#CBD5E1` / `#E2E8F0` alpha) + minimal bleed |

---

## 3. Three-Layer Token Architecture

```text
Layer 1: PRIMITIVE   ──▶  Raw hex values, 4dp spacing scale, type sizes, radii, raw shadows
       │
       ▼
Layer 2: SEMANTIC    ──▶  Theme-resolved roles (bgCanvas, bgSurfaceElevated, textPrimary, borderSpecularTop)
       │
       ▼
Layer 3: COMPONENT   ──▶  BentoCard, HeroVaultCard, PrimaryCtaButton, AmountInput, TokenTile, PopupShell
```

> **Compliance Rule:** UI widgets must never hardcode raw hex colors, ad-hoc radii, or unscaled text styles. All widgets consume Layer 2 or Layer 3 tokens via `Theme.of(context).extension<EquinoxDesignTokens>()!` (or `context.eqxTokens`).

---

## 4. Layer 1 — Primitive Tokens

### 4.1 Color Primitives

#### Neutral & Architectural Foundations
| Token | Hex | Usage Role |
| :--- | :--- | :--- |
| `obsidian-950` | `#07090E` | Obsidian root canvas |
| `obsidian-900` | `#0B0E16` | Obsidian glass card bottom stop |
| `obsidian-850` | `#111622` | Obsidian elevated glass surface |
| `obsidian-800` | `#171E2E` | Obsidian raised interactive surface |
| `obsidian-700` | `#1F293D` | Obsidian hover surface |
| `charcoal-950` | `#0A0908` | Gold root warm charcoal canvas |
| `charcoal-900` | `#0F0D0B` | Gold glass card bottom stop |
| `charcoal-850` | `#15120F` | Gold elevated glass surface |
| `charcoal-800` | `#1F1A15` | Gold raised interactive surface |
| `charcoal-700` | `#2B231B` | Gold hover surface |
| `oled-950` | `#000000` | Pure OLED zero-emission black |
| `oled-900` | `#05070B` | OLED glass card bottom stop |
| `oled-850` | `#080A0F` | OLED elevated surface |
| `oled-800` | `#10141D` | OLED raised interactive surface |
| `oled-700` | `#181F2D` | OLED hover surface |

#### Brand & Metallic Accents
| Token | Hex | Notes |
| :--- | :--- | :--- |
| `emerald-400` | `#34D399` | High-luminance positive data text |
| `emerald-500` | `#00E599` | Obsidian primary emerald |
| `emerald-600` | `#00C27E` | Obsidian primary gradient end |
| `emerald-950` | `#031911` | Text on emerald CTA |
| `titanium-100` | `#F4F7FB` | Crisp titanium white text |
| `titanium-200` | `#D7E0EC` | Brushed titanium highlight |
| `titanium-300` | `#B8C4D4` | Titanium metallic accent |
| `titanium-400` | `#A8B3C5` | Secondary titanium copy |
| `titanium-500` | `#8391A7` | Muted titanium label (≥5.2:1 AA) |
| `titanium-600` | `#56657F` | Interactive idle border (≥3.07:1 AA) |
| `champagne-100` | `#FBF7EE` | Warm ivory primary text |
| `champagne-200` | `#F0D89C` | Specular gold crest |
| `champagne-300` | `#E5C17B` | Brushed champagne gold primary |
| `champagne-400` | `#C89F52` | Champagne gold gradient end |
| `champagne-500` | `#C9BDAA` | Warm champagne secondary text |
| `bronze-400` | `#9B8E7B` | Muted bronze taupe text (≥5.38:1 AA) |
| `bronze-600` | `#7A5E3B` | Interactive bronze border (≥3.3:1 AA) |
| `bronze-800` | `#5C3D1E` | Deep bronze glow & rim shadow |
| `bronze-900` | `#2E1E0E` | Deep bronze architectural shadow |
| `bronze-950` | `#140E05` | Text on champagne gold CTA |
| `platinum-50` | `#FFFFFF` | OLED pure white primary text |
| `platinum-200` | `#E2E8F0` | OLED brushed platinum primary |
| `platinum-300` | `#CBD5E1` | OLED hairline rim base |
| `platinum-400` | `#B4BDCB` | OLED secondary mist text |
| `platinum-500` | `#8A94A6` | OLED sterling muted text (≥6.02:1 AA) |
| `platinum-600` | `#5B677B` | OLED interactive idle border (≥3.35:1 AA) |
| `ice-400` | `#38BDF8` | OLED / info sapphire-cyan accent |

#### Semantic Status Primitives
| Token | Hex | Purpose |
| :--- | :--- | :--- |
| `status-success-text` | `#34D399` | Positive PnL / verified text & icons |
| `status-success-fill` | `#10B981` | Positive badge / pill background |
| `status-warning-text` | `#F59E0B` | Slippage / gas spike warning |
| `status-danger-text` | `#FB7185` | Risk / error text & icons (≥6.15:1 AA) |
| `status-danger-fill` | `#E11D48` | Destructive solid CTA background |
| `status-info-text` | `#38BDF8` | Network / sync info indicator |

### 4.2 Spacing Primitives (`4px` Architectural Grid)
| Token | Value | Token | Value |
| :--- | :--- | :--- | :--- |
| `space-0` | `0px` | `space-5` | `20px` |
| `space-0.5` | `2px` | `space-6` | `24px` |
| `space-1` | `4px` | `space-8` | `32px` |
| `space-1.5` | `6px` | `space-10` | `40px` |
| `space-2` | `8px` | `space-12` | `48px` |
| `space-3` | `12px` | `space-14` | `56px` |
| `space-4` | `16px` | `space-16` | `64px` |

### 4.3 Bento-Grid Border Radius Primitives
| Token | Value | Architectural Role |
| :--- | :--- | :--- |
| `radius-xs` | `8px` | Micro badges, inline chips, status tags |
| `radius-sm` | `12px` | Inputs, primary/secondary buttons, dropdown rows |
| `radius-bento-sm` | `16px` | Compact bento tiles, Chrome Extension `380×600` cards |
| `radius-bento-md` | `20px` | Standard bento cards, Android cards, token list containers |
| `radius-bento-lg` | `24px` | Hero vault card, Desktop bento showcase panels, modal sheets |
| `radius-pill` | `999px` | Network switcher pill, search command bar, capsules |

### 4.4 Typography Primitives & `tabularFigures`
- **Primary Sans (`sans`):** `Plus Jakarta Sans` (fallback: `Inter`, system sans) — clean geometric readability for headings, labels, and navigation.
- **Monospace / Hash (`mono`):** `JetBrains Mono` (fallback: `Roboto Mono`, monospace) — wallet addresses, tx hashes, hex calldata.
- **Mandatory Numeric Rule:** Every balance, fiat quote, APR, gas fee, price delta, and countdown uses `fontFeatures: [FontFeature.tabularFigures()]` (`tnum`) to guarantee zero horizontal layout jitter during live WebSocket market ticks.

| Scale Token | Size | Line Height | Weight | Letter Spacing | `tabularFigures` |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `type-display-hero` | `34px` | `40px` (`1.18`) | `700` | `-0.8px` | **Yes** |
| `type-balance-lg` | `26px` | `32px` (`1.23`) | `700` | `-0.5px` | **Yes** |
| `type-heading-lg` | `22px` | `28px` (`1.27`) | `600` | `-0.3px` | Optional |
| `type-heading-md` | `18px` | `24px` (`1.33`) | `600` | `-0.2px` | Optional |
| `type-title-sm` | `15px` | `20px` (`1.33`) | `600` | `-0.1px` | Optional |
| `type-body` | `14px` | `20px` (`1.43`) | `400` | `0px` | Optional |
| `type-numeric-md` | `14px` | `20px` (`1.43`) | `600` | `0px` | **Yes** |
| `type-label` | `12px` | `16px` (`1.33`) | `500` | `0.2px` | Optional |
| `type-numeric-sm` | `12px` | `16px` (`1.33`) | `600` | `0.1px` | **Yes** |
| `type-caption` | `11px` | `14px` (`1.27`) | `500` | `0.3px` | **Yes** |
| `type-mono-hash` | `12px` | `16px` (`1.33`) | `500` | `0px` | **Yes** |

### 4.5 Motion & Breakpoint Primitives
- **Durations:** `duration-instant = 80ms`, `duration-fast = 150ms` (hover/press), `duration-medium = 240ms` (skin lerp / sheet), `duration-slow = 360ms` (hero reveal).
- **Curves:** `curve-architectural = Cubic(0.22, 1.0, 0.36, 1.0)` (decelerated precision snap), `curve-exit = Cubic(0.4, 0.0, 1.0, 1.0)`.
- **Breakpoints:**
  - `extensionPopup`: `width <= 420px` (optimized for `380×600` Chrome Extension popup)
  - `mobile`: `420px < width < 900px` (Android / handheld)
  - `desktop`: `width >= 900px` (Desktop workstation multi-column bento)

---

## 5. Layer 2 — Semantic Tokens (Resolved Per Skin)

### 5.1 Surface, Foreground & Accent Matrix
| Semantic Token | Obsidian (Default) | Gold | OLED |
| :--- | :--- | :--- | :--- |
| `bgCanvas` | `#07090E` | `#0A0908` | `#000000` |
| `bgSurface` | `#0D111A` | `#100E0B` | `#05070B` |
| `bgSurfaceElevated` | `#111622` | `#15120F` | `#080A0F` |
| `bgSurfaceRaised` | `#171E2E` | `#1F1A15` | `#10141D` |
| `bgSurfaceHover` | `#1F293D` | `#2B231B` | `#181F2D` |
| `bgInputWell` | `#05070B` | `#070605` | `#020305` |
| `bgGlassOverlay` | `#CC111622` (`80%`) | `#CC15120F` (`80%`) | `#D9080A0F` (`85%`) |
| `textPrimary` | `#F4F7FB` | `#FBF7EE` | `#FFFFFF` |
| `textSecondary` | `#A8B3C5` | `#C9BDAA` | `#B4BDCB` |
| `textMuted` | `#8391A7` | `#9B8E7B` | `#8A94A6` |
| `textDisabled` | `#6D7A8E` | `#7A6F5E` | `#727C8E` |
| `accentPrimary` | `#00E599` | `#E5C17B` | `#E2E8F0` |
| `accentPrimaryEnd` | `#00C27E` | `#C89F52` | `#94A3B8` |
| `onAccentPrimary` | `#031911` | `#140E05` | `#090D16` |
| `accentSecondary` | `#B8C4D4` *(Titanium)* | `#F0D89C` *(Champagne)* | `#38BDF8` *(Ice Cyan)* |
| `onAccentSecondary` | `#07090E` | `#140E05` | `#041520` |
| `borderHairline` | `#1AFFFFFF` (`10%` white) | `#29E5C17B` (`16%` gold) | `#24E2E8F0` (`14%` platinum) |
| `borderSpecularTop` | `#3DF4F7FB` (`24%` titanium) | `#4DE5C17B` (`30%` gold) | `#38CBD5E1` (`22%` silver) |
| `borderInteractive` | `#56657F` | `#7A5E3B` | `#5B677B` |
| `borderFocus` | `#00E599` | `#E5C17B` | `#E2E8F0` |
| `shadowKey` | `#9E000000` (`62%` black) | `#A6180F05` (`65%` deep bronze-black) | `#CC000000` (`80%` black) |
| `shadowAmbient` | `#5207090E` (`32%` obsidian) | `#4D5C3D1E` (`30%` deep bronze) | `#1FE2E8F0` (`12%` platinum rim halo) |

### 5.2 Architectural Gradients & Double-Layer Elevation Specs
| Semantic Token | Obsidian | Gold | OLED |
| :--- | :--- | :--- | :--- |
| `gradientCardSurface` | Top `#151C2B` → Bottom `#0B0E16` | Top `#1B1611` → Bottom `#0E0B08` | Top `#0D111A` → Bottom `#030407` |
| `gradientPrimaryCta` | TopLeft `#00E599` → BottomRight `#00C27E` | TopLeft `#F0D89C` → BottomRight `#C89F52` | TopLeft `#F1F5F9` → BottomRight `#CBD5E1` |
| `gradientSpecularRim` | Top `#3DF4F7FB` → Mid `#14B8C4D4` → Bottom `#05FFFFFF` | Top `#4DF0D89C` → Mid `#1EE5C17B` → Bottom `#085C3D1E` | Top `#38F8FAFC` → Mid `#1CE2E8F0` → Bottom `#0ACBD5E1` |
| `elevationLow` (2 layers) | L1: `(0,2) blur 6 #7A000000`<br>L2: `(0,8) blur 18 #3D07090E` | L1: `(0,2) blur 6 #80140C04`<br>L2: `(0,8) blur 20 #425C3D1E` | L1: `(0,1) blur 4 #99000000`<br>L2: `(0,0) blur 0 spread 0.5 #1AE2E8F0` |
| `elevationMedium` (2 layers) | L1: `(0,4) blur 10 #8F000000`<br>L2: `(0,16) blur 32 #4D07090E` | L1: `(0,4) blur 10 #99140C04`<br>L2: `(0,16) blur 34 #4D5C3D1E` | L1: `(0,4) blur 12 #B3000000`<br>L2: `(0,12) blur 24 #1494A3B8` |
| `elevationHigh` (2 layers) | L1: `(0,8) blur 16 #A6000000`<br>L2: `(0,24) blur 48 #6604060A` | L1: `(0,8) blur 16 #AD120A03`<br>L2: `(0,24) blur 48 #5C5C3D1E` | L1: `(0,8) blur 18 #CC000000`<br>L2: `(0,20) blur 36 #1AE2E8F0` |

---

## 6. WCAG AA Mathematical Contrast Verification Matrix

> **Formula (WCAG 2.1):**  
> $L = 0.2126 R_{\text{lin}} + 0.7152 G_{\text{lin}} + 0.0722 B_{\text{lin}}$, where $C_{\text{lin}} = C / 12.92$ if $C \le 0.04045$ else $((C + 0.055)/1.055)^{2.4}$.  
> $\text{CR} = (L_1 + 0.05) / (L_2 + 0.05)$.  
> **Targets:** Normal Text `≥ 4.5:1` (AA) / `≥ 7.0:1` (AAA) · Large Text & Interactive UI Borders `≥ 3.0:1`.

| Skin | Foreground / Accent | $L_{\text{fg}}$ | Background / Surface | $L_{\text{bg}}$ | Contrast Ratio | WCAG Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Obsidian** | `textPrimary` `#F4F7FB` | `0.9272` | `bgCanvas` `#07090E` | `0.0027` | **18.53 : 1** | **AAA Pass** |
| **Obsidian** | `textPrimary` `#F4F7FB` | `0.9272` | `bgSurfaceElevated` `#111622` | `0.0081` | **16.82 : 1** | **AAA Pass** |
| **Obsidian** | `textSecondary` `#A8B3C5` | `0.4460` | `bgSurfaceRaised` `#171E2E` | `0.0131` | **7.86 : 1** | **AAA Pass** |
| **Obsidian** | `textMuted` `#8391A7` | `0.2787` | `bgSurfaceRaised` `#171E2E` | `0.0131` | **5.21 : 1** | **AA Pass** |
| **Obsidian** | `accentPrimary` `#00E599` | `0.5833` | `bgSurfaceElevated` `#111622` | `0.0081` | **10.90 : 1** | **AAA Pass** |
| **Obsidian** | `onAccentPrimary` `#031911` | `0.0076` | `accentPrimary` `#00E599` | `0.5833` | **11.00 : 1** | **AAA Pass** |
| **Obsidian** | `onAccentPrimary` `#031911` | `0.0076` | `accentPrimaryEnd` `#00C27E` | `0.4010` | **7.84 : 1** | **AAA Pass** |
| **Obsidian** | `borderInteractive` `#56657F` | `0.1281` | `bgSurfaceElevated` `#111622` | `0.0081` | **3.07 : 1** | **AA UI Pass** |
| **Gold** | `textPrimary` `#FBF7EE` | `0.9310` | `bgCanvas` `#0A0908` | `0.0028` | **18.59 : 1** | **AAA Pass** |
| **Gold** | `textSecondary` `#C9BDAA` | `0.5172` | `bgSurfaceElevated` `#15120F` | `0.0063` | **10.08 : 1** | **AAA Pass** |
| **Gold** | `textMuted` `#9B8E7B` | `0.2775` | `bgSurfaceRaised` `#1F1A15` | `0.0109` | **5.38 : 1** | **AA Pass** |
| **Gold** | `accentPrimary` `#E5C17B` | `0.5623` | `bgSurfaceElevated` `#15120F` | `0.0063` | **10.88 : 1** | **AAA Pass** |
| **Gold** | `onAccentPrimary` `#140E05` | `0.0047` | `accentPrimary` `#E5C17B` | `0.5623` | **11.19 : 1** | **AAA Pass** |
| **Gold** | `onAccentPrimary` `#140E05` | `0.0047` | `accentPrimaryEnd` `#C89F52` | `0.3769` | **7.80 : 1** | **AAA Pass** |
| **Gold** | `borderInteractive` `#7A5E3B` | `0.1380` | `bgSurfaceElevated` `#15120F` | `0.0063` | **3.34 : 1** | **AA UI Pass** |
| **OLED** | `textPrimary` `#FFFFFF` | `1.0000` | `bgCanvas` `#000000` | `0.0000` | **21.00 : 1** | **AAA Pass** |
| **OLED** | `textSecondary` `#B4BDCB` | `0.5041` | `bgSurfaceRaised` `#10141D` | `0.0070` | **9.72 : 1** | **AAA Pass** |
| **OLED** | `textMuted` `#8A94A6` | `0.2933` | `bgSurfaceRaised` `#10141D` | `0.0070` | **6.02 : 1** | **AA Pass** |
| **OLED** | `accentPrimary` `#E2E8F0` | `0.8018` | `bgCanvas` `#000000` | `0.0000` | **17.04 : 1** | **AAA Pass** |
| **OLED** | `onAccentPrimary` `#090D16` | `0.0050` | `accentPrimary` `#E2E8F0` | `0.8018` | **15.49 : 1** | **AAA Pass** |
| **OLED** | `borderInteractive` `#5B677B` | `0.1411` | `bgSurfaceRaised` `#10141D` | `0.0070` | **3.35 : 1** | **AA UI Pass** |
| **Universal** | `statusSuccessText` `#34D399` | `0.5420` | `bgSurfaceRaised` (Obsidian) `#171E2E` | `0.0131` | **9.38 : 1** | **AAA Pass** |
| **Universal** | `statusWarningText` `#F59E0B` | `0.4388` | `bgSurfaceRaised` (Obsidian) `#171E2E` | `0.0131` | **7.75 : 1** | **AAA Pass** |
| **Universal** | `statusDangerText` `#FB7185` | `0.3379` | `bgSurfaceRaised` (Obsidian) `#171E2E` | `0.0131` | **6.15 : 1** | **AA Pass** |
| **Universal** | `#FFFFFF` on `statusDangerFill` `#E11D48` | `1.0` / `0.1736` | — | — | **4.70 : 1** | **AA Pass** |
| **Universal** | `statusInfoText` `#38BDF8` | `0.4402` | `bgSurfaceRaised` (Obsidian) `#171E2E` | `0.0131` | **7.77 : 1** | **AAA Pass** |

---

## 7. Layer 3 — Component Tokens & Platform Rules

### 7.1 Bento Card (`EqxBentoCard`)
| Property | Chrome Extension (`380×600`) | Android (Mobile) | Desktop (≥900px) |
| :--- | :--- | :--- | :--- |
| `background` | `gradientCardSurface` | `gradientCardSurface` | `gradientCardSurface` |
| `border` | `1.0px` (`0.75px` OLED) `borderHairline` + top-lit `borderSpecularTop` | Same | Same (+ hover lift `-1.5px`) |
| `borderRadius` | `16px` (`radius-bento-sm`) | `20px` (`radius-bento-md`) | `20px` standard / `24px` hero (`radius-bento-lg`) |
| `padding` | `12px` (`space-3`) | `16px` (`space-4`) | `20px` (`space-5`) |
| `shadow` | `elevationLow` | `elevationMedium` | `elevationMedium` / `elevationHigh` |

### 7.2 Primary CTA Button (`EqxPrimaryButton`)
| State | Background | Text Color | Border | Shadow |
| :--- | :--- | :--- | :--- | :--- |
| **Default** | `gradientPrimaryCta` | `onAccentPrimary` | None (`borderSpecularTop` `1px` top sheen optional) | `ctaGlow` (`accentPrimary @ 24%`, blur `16px`) |
| **Hover** | `accentPrimary` lightened `8%` → `accentPrimaryEnd` | `onAccentPrimary` | None | `ctaGlow` (`accentPrimary @ 36%`, blur `22px`) |
| **Pressed** | `accentPrimaryEnd` (scale `0.985`, `80ms`) | `onAccentPrimary` | None | `elevationLow` |
| **Disabled** | `bgSurfaceRaised` | `textDisabled` | `1px` `borderHairline` | None |
| **Min Height** | `42px` (popup compact) | `48dp` (Android touch target) | `44px` (Desktop) | — |

### 7.3 Financial Amount Input (`EqxAmountInput`)
| Property | Token Mapping |
| :--- | :--- |
| `background` | `bgInputWell` |
| `borderIdle` | `1px` `borderInteractive` (≥3.0:1 contrast) |
| `borderFocused` | `1.5px` `borderFocus` + outer halo `accentPrimary @ 16%` |
| `borderError` | `1.5px` `statusDangerText` (`#FB7185`) |
| `radius` | `12px` (`radius-sm`) |
| `valueStyle` | `type-balance-lg` or `type-numeric-md` (**mandatory `tabularFigures`**) |

### 7.4 Chrome Extension `380×600` Shell (`EqxExtensionPopupShell`)
- **Viewport Lock:** `380px × 600px` fixed container, `bgCanvas` root, `12px` horizontal padding, `8px` bento grid gap.
- **Header Height:** `52px` (network pill + active account chip + skin quick-switch).
- **Bottom Action Dock:** `60px` height with `bgGlassOverlay`, `1px` top `borderSpecularTop`, `safe` bottom padding `8px`.
- **Scroll Safety:** Scrollable bento body always receives `paddingBottom: 72px` so rows never tuck behind the docked nav bar.
