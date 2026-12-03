# palette

## 1.0.0-beta.1

### Minor Changes

- [#106](https://github.com/VinSpee/undertone/pull/106) [`cd9d2c7`](https://github.com/VinSpee/undertone/commit/cd9d2c74aff5283c4634a4c62977eca4dee66a69) Thanks [@VinSpee](https://github.com/VinSpee)! - Redesigned the Undertone brand system, website, and on-device screens for Gamut and PALETTE.
  
  - **Gamut**: Added the 4-bit indexed Option 4 Amp Grille boot mark (`firmware/apps/gamut/ui_sprite.h`) with a tube warm-up and pilot-lamp ignition boot animation inside the 600 ms boot hold, shared unlit rescue palette for UBOOT, recessed top-plate grille bezel, and warmer tube-amber warning tone (`0xF5C4`).
  - **PALETTE**: Added dedicated boot, animated four-ink run-off, failed-start, and UBOOT rescue screens (`ui_hooks.h`, `ui_boot.h`, `ui_sprite.h`), replaced leftover orange selection highlights with module-colored inks and Undertone Bone, and added a live chain-order four-ink rule plus per-module amount bars.
  - **Base & Tools**: Added `ui_sprite4` / `ui_sprite4_sub` in `firmware/ui_text.h`, the `OP_BOOT_ANIM` hook in `firmware/base/boot_screens.h`, `tools/mksprite.py`, vector logo suites under `assets/logo/`, and the redesigned `docs/index.html`, `docs/install.html`, and `docs/editor.html` pages.

### Patch Changes

- [#70](https://github.com/VinSpee/undertone/pull/70) [`6c70d1b`](https://github.com/VinSpee/undertone/commit/6c70d1b46e9f4bb3ca38121bbe00a4b1197c5499) Thanks [@VinSpee](https://github.com/VinSpee)! - MIDI clock sent over USB now sets the delay time (Gamut, with CLOCK > DELAY on) and PALETTE's tempo: the pedal now notes when each USB MIDI message arrives, which it never did before, so it could not time the clock.
