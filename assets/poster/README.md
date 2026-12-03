# Undertone Poster Asset

Self-contained source and rendered output for the Undertone promotional poster (`undertone-poster.png`, `1800 × 2400`).

## Files

- `undertone-poster.png` — Final 2× retina rendered poster (`1800 × 2400`).
- `undertone-poster.html` — Reproducible HTML/CSS source (inverted Electric Lime `UNDERTONE` SVG wordmark with `FA-007` dip-pen flourishes, `Besley` + `Bricolage Grotesque` + `Azeret Mono` hierarchy, and the `Gamüt` / `PALETTE` firmware panels).
- `fa007-illustration-ink.png` — Pure spot-ink illustration (`#0b0b0a`, `#c4f542`, `#00747a` on transparent paper; zero grey).
- `fonts/` — Self-hosted SIL OFL 1.1 variable WOFF2 fonts:
  - `anybody-latin.woff2` — Anybody (Etcetera Type Co., SIL OFL 1.1)
  - `besley-latin.woff2`, `besley-italic-latin.woff2` — Besley (Owen Earl / Indestructible Type, SIL OFL 1.1)
  - `bricolage-grotesque-latin.woff2` — Bricolage Grotesque (Mathieu Triay, SIL OFL 1.1)
  - `azeret-mono-latin.woff2` — Azeret Mono (Displaay, SIL OFL 1.1)

## Rebuild

From the repository root (requires Python 3 + Playwright):

```bash
python3 .claude/skills/undertone-visual-style/scripts/render_poster.py \
  --html assets/poster/undertone-poster.html \
  --output assets/poster/undertone-poster.png
```

See `.claude/skills/undertone-visual-style/SKILL.md` for the full visual style contract and illustration ink-separation pipeline.
