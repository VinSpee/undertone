---
name: undertone-visual-style
description: Produce Undertone promotional posters, illustrations, social cards, and print-style marketing assets that match Undertone's established visual identity — FA-007 Frenetic Scratch-Ink Caricature pure spot-ink artwork (zero grey), inverted Electric Lime Anybody wordmark with hand-inked dip-pen flourishes, and Besley + Bricolage Grotesque + Azeret Mono editorial typography. Use when creating or updating Undertone advertisements, release posters, feature art, or matching illustrations.
---

# Undertone Visual Style

This skill defines the visual identity, illustration rules, typography hierarchy, and reproducible build pipeline for Undertone marketing posters and matching illustrations (reference artifact: `assets/poster/undertone-poster.png`, source: `assets/poster/undertone-poster.html`).

## 1. Color Palette & Strict Zero-Grey Ink Rule

Undertone print and illustration work uses a strict flat spot-ink palette directly on warm Bone paper — **no grey washes, no pencil shading, no blurred drop shadows, and no gradients**.

| Role | Token | Hex | Usage |
| --- | --- | --- | --- |
| Paper ground | `--surface-paper` | `#efefe7` (site `--bone`: `#f2f0e9`) | Uncoated warm editorial paper with subtle fractal-noise grain |
| Primary ink | `--surface-ink` / `--ink-primary` | `#0b0b0a` | Pure dip-pen linework, cross-hatching, frames, dark panel surface, shadows |
| Hero brand accent | `--surface-lime` / `--accent-lime` | `#c4f542` | Inverted wordmark fill, sonic burst plates, pedal/laptop screens, tagline highlight, Gamüt panel |
| Secondary registration accent | `--accent-teal` | `#00747a` | Wordmark upper-right counter-shift, footer URL underline, sparse pedal edge shading |
| Dark-surface primary copy | `--ink-on-dark` | `#f2f0e9` | Headings and role subtitles on `#0b0b0a` panels |
| Dark-surface body copy | `--ink-on-dark-muted` | `#dfddd3` | Body copy on `#0b0b0a` panels (never cold grey) |
| Lime-surface body copy | `--ink-on-lime` | `#181e06` | Subtitles and body copy on `#c4f542` panels |
| Colophon metadata | `--ink-muted` | `#403e38` | Hardware/license footer copy on Bone paper (>9:1 contrast) |

**Hard bans:**
- Never put bare `#c4f542` Electric Lime text directly on light Bone paper; always pair lime with `#0b0b0a` ink (black ink text on lime highlight, or lime fill stroked in black).
- Never use grey fills, soft tonal washes, or grey shading inside illustrations. Value and depth come strictly from crisp `#0b0b0a` dip-pen cross-hatching and solid spot-color plates.

## 2. Illustration Style Contract (`FA-007` Pure Spot-Ink)

All matching illustrations follow hand-drawn style **`FA-007` · Frenetic Scratch-Ink Caricature** (index reference: Ronald Searle):

- **Core visual traits**: Frenetic scratchy dip-pen linework, broken jagged ink strokes, dense expressive cross-hatching, asymmetrical nib flicks and ink splatters, gangly elongated caricature proportions, sharp angular exaggeration, and explosive kinetic energy.
- **Linework & color rules**: Strictly pure `#0b0b0a` Black ink and `#c4f542` Electric Lime bursts (with optional sparing `#00747a` Deep Teal hardware accents) directly on Bone paper — zero grey washes or soft shading.
- **Prompting rule (when generating new artwork)**:
  - Attach the `FA-007` style reference image if using an uncalibrated model (such as Gemini) and include this reference-isolation block verbatim:
    `Use the attached image only as a style reference. Extract only its stylistic qualities, such as linework, brushwork, medium, material texture, color tendencies, and overall visual language. Do not use, copy, or carry over any subject, person, animal, clothing, prop, action, pose, setting, background, composition, layout, text, or story from the reference image. The user's written theme is the sole source for the image content.`
  - Never include alphanumeric style or color IDs (such as `FA-007`) inside the image-generation prompt itself.
- **Mandatory zero-grey post-processing**: Image models routinely add grey wash shading even when instructed not to. Always run `scripts/ink_separate.py` on generated illustrations to upsample 2× and separate the artwork into strictly pure spot inks (`#0b0b0a`, `#c4f542`, optional `#00747a`) on a transparent background while preserving fine pen strokes via local-contrast detection:

```bash
python3 .claude/skills/undertone-visual-style/scripts/ink_separate.py \
  --input raw-art.png \
  --output assets/poster/new-illustration-ink.png
```

Verify the script prints only the pure spot-ink RGB values (`[11, 11, 10]`, `[196, 245, 66]`, and optionally `[0, 116, 122]`).

## 3. Wordmark & Header Lockup (Inverted Lime + `FA-007` Dip-Pen Flourish)

The canonical Undertone logo drops any solid rectangle box and integrates directly with the `FA-007` illustration language (saved in `references/logo-light.svg` for Bone/light surfaces and `references/logo-dark.svg` for `#0b0b0a` dark navbars):

- **Typeface**: `Anybody` (`font-weight: 900`, `font-variation-settings: "wdth" 130`, `letter-spacing: -0.01em`, `81.9px` inside the `796×164` viewBox, all caps).
- **Three-layer SVG lockup** (so outlines never choke interior counters):
  1. **Upper-right registration offset**: `#00747a` Deep Teal on light grounds (`#f2f0e9` Bone on `#0b0b0a` dark navbars), shifted `(+8, -7)`.
  2. **Lower-left cast shadow**: `#0b0b0a` solid Black on light grounds (`#00747a` Deep Teal on dark navbars), shifted `(-9, +10)`.
  3. **Front letterforms**: `#c4f542` Electric Lime fill with a `6.5px` `#0b0b0a` Black stroke (`stroke-linejoin: round; paint-order: stroke fill`).
- **Authentic `FA-007` dip-pen flourishes** (never use uniform straight stick rays, smooth geometric curves, or round `<circle>` dots):
  - **Light-ground hero/poster lockup (`references/logo-light.svg`)**: Needle-pointed jagged Z-lightning bolts with loose off-register `#c4f542` fills and tapered `#0b0b0a` dip-pen outlines, coiled wire spring squiggles, an irregular needle-spiky guitar-waveform seismograph underline over loose `#c4f542` brush swipes, and asymmetric lumpy ink-blot splatter clusters.
  - **Dark-navbar compact lockup (`references/logo-dark.svg`)**: Simplified `#c4f542` jagged Z-bolts and seismograph baseline around the same inverted lime wordmark so it remains razor-legible at `32px`–`38px` bar height.
  - **Cut-out / knockout (`references/logo-cutout.svg`, `assets/logo/undertone-logo-cutout.svg`)**: Font-independent pure-vector paths (`currentColor`, default `#0b0b0a`) with letter interiors punched out transparent via SVG mask so any colored surface shines through cleanly.
  - **Single-color silhouette (`references/logo-silhouette.svg`, `assets/logo/undertone-logo-silhouette.svg`)**: Pure 1-ink solid vector silhouette (`currentColor`, no masks or hairlines) for silkscreen, laser etching, enclosure markings, vinyl cutting, and monochrome merch.

### Sibling Sub-Brand Logos (`assets/logo/` & `references/`)

Both sub-brands share the exact `Anybody` (`900`, `wdth: 130`) outlined wordmark and `FA-007` tapered dip-pen vocabulary, each grounded in its own firmware colors:

- **Gamüt — Amp Grille Appliance** (`gamut-logo-color.svg`, `gamut-logo-cutout.svg`, `gamut-logo-silhouette.svg`): Slightly skewed hand-inked dark speaker-cabinet housing (`#0b0b0a`) with cross-hatched pen depth, a 16-hole Braun grille (15 transparent punched holes + 1 lit `#5abe52` Lamp Green pilot LED), Housing Bone (`#f6f6ee`) letters, and Warm Amber (`#f6b824`) offset.
- **PALETTE — Four-Ink Paint Run-Off** (`palette-logo-color.svg`, `palette-logo-dark.svg`, `palette-logo-cutout.svg`, `palette-logo-silhouette.svg`): Bone letters outlined in Black ink with wet hand-inked paint drips and splashes in PALETTE's four real module colors (`#ff3131` Character, `#ffce00` Movement, `#4ae35a` Diffusion, `#3aaaff` Texture). Use `palette-logo-dark.svg` on `#0b0b0a` dark surfaces.

## 4. Typography System & Hierarchy

All fonts are self-hosted SIL OFL 1.1 variable WOFF2 files in `assets/poster/fonts/` — never substitute system sans-serifs or overused defaults (`Inter`, `Roboto`, `Fraunces`, `Space Grotesk`, `Plus Jakarta Sans`, `Geist`).

| Tier | Role | Family | Weight / Settings | Notes |
| --- | --- | --- | --- | --- |
| 1 | Brand wordmark | `Anybody` | `900`, `wdth: 130`, `-0.01em` | Locked brand mark |
| 2 | Tagline & firmware titles | `Besley` | `800`–`900`, Italic for highlighted phrase | 1845 London Clarendon slab serif. Tagline: `Your pedal.` upright on paper + `Your firmware.` bold italic in a tight `#c4f542` highlight. Optically balance title-case **Gamüt** (`35px`, optional rock umlaut on poster art) and all-caps **PALETTE** (`31px`) with `text-box: trim-both cap alphabetic`. |
| 3 | Role subtitles & body copy | `Bricolage Grotesque` | `700` subtitle (`16px`), `500` body (`15px`) | `text-wrap: pretty`. On dark `#0b0b0a` panels, compensate on all three perceptual axes: `line-height: 1.54` (vs `1.48` on lime), `letter-spacing: 0.012em`, and warm `#dfddd3` tint. |
| 4 | Hardware specs & URL | `Azeret Mono` | `600`–`700`, `tabular-nums`, `12px`–`15px` | Strictly for real data/measurements (`12 NAM AMPS · 8 IR SLOTS · 52 PRESETS`) and the `undertone.vinspee.me` footer anchor underlined in `#00747a` (`2.5px`, `4px` offset). |

**Layout & craft guardrails:**
- **No eyebrows or kickers** above headings; place role subtitles below the heading.
- **No section numbers** (`01 / 02`) unless sequence carries meaning.
- **No hard zero-blur card shadows** (`box-shadow: 4px 4px 0`); rely on crisp `2.5px solid #0b0b0a` borders and high-contrast lime/black surface polarity.
- **Minimum sizes & leading**: Body copy `>= 14px`, spec metadata `>= 12px`, multi-line `line-height >= 1.35`.

## 5. Rendering & Verification Workflow

1. Copy or edit `assets/poster/undertone-poster.html` (or `references/poster-template.html`), keeping relative links to `fonts/*.woff2` and the spot-ink artwork PNG.
2. Render at 2× retina (`900 × 1200` viewport → `1800 × 2400` print PNG) using Playwright:

```bash
python3 .claude/skills/undertone-visual-style/scripts/render_poster.py \
  --html assets/poster/undertone-poster.html \
  --output assets/poster/undertone-poster.png
```

3. Verify the finished poster before shipping:
   - Confirm all font faces report `loaded` in the renderer output.
   - If `impeccable` is installed, run `impeccable detect --json --scope type <html-path>` and verify zero findings (`[]`).
   - Visually inspect the rendered PNG (plus a 1:1 close-up crop of linework and accents) to confirm zero grey washes, crisp umlauts/lettering, clean paper margins, and zero text overlap.
