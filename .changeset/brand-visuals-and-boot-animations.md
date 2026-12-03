---
"openpocket": minor
"palette": minor
"base": minor
"tools": minor
---

Redesigned the Undertone brand system, website, and on-device screens for Gamut and PALETTE.

- **Gamut**: Added the 4-bit indexed Option 4 Amp Grille boot mark (`firmware/apps/gamut/ui_sprite.h`) with a tube warm-up and pilot-lamp ignition boot animation inside the 600 ms boot hold, shared unlit rescue palette for UBOOT, recessed top-plate grille bezel, and warmer tube-amber warning tone (`0xF5C4`).
- **PALETTE**: Added dedicated boot, animated four-ink run-off, failed-start, and UBOOT rescue screens (`ui_hooks.h`, `ui_boot.h`, `ui_sprite.h`), replaced leftover orange selection highlights with module-colored inks and Undertone Bone, and added a live chain-order four-ink rule plus per-module amount bars.
- **Base & Tools**: Added `ui_sprite4` / `ui_sprite4_sub` in `firmware/ui_text.h`, the `OP_BOOT_ANIM` hook in `firmware/base/boot_screens.h`, `tools/mksprite.py`, vector logo suites under `assets/logo/`, and the redesigned `docs/index.html`, `docs/install.html`, and `docs/editor.html` pages.
