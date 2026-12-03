#!/usr/bin/env python3
"""Render an Undertone HTML poster template to a 2x print-sharp PNG using Playwright."""
from __future__ import annotations

import argparse
from pathlib import Path
from playwright.sync_api import sync_playwright


def find_chromium_executable() -> str | None:
    cache_root = Path.home() / "Library" / "Caches" / "ms-playwright"
    if cache_root.is_dir():
        shells = sorted(cache_root.glob("chromium_headless_shell-*/chrome-headless-shell-*/chrome-headless-shell"), reverse=True)
        if shells:
            return str(shells[0])
    chrome = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    if chrome.is_file():
        return str(chrome)
    return None


def render_poster(
    html_path: Path,
    out_path: Path,
    *,
    width: int = 900,
    height: int = 1200,
    scale: int = 2,
    svg_wordmark_target: float = 692.0,
) -> None:
    html_abs = html_path.resolve()
    out_abs = out_path.resolve()
    out_abs.parent.mkdir(parents=True, exist_ok=True)

    launch_kwargs: dict[str, object] = {}
    exe = find_chromium_executable()
    if exe:
        launch_kwargs["executable_path"] = exe

    with sync_playwright() as p:
        try:
            browser = p.chromium.launch()
        except Exception:
            if not launch_kwargs:
                raise
            browser = p.chromium.launch(**launch_kwargs)

        page = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=scale)
        page.goto(html_abs.as_uri(), wait_until="load")
        page.evaluate("() => document.fonts.ready")

        # Auto-fit SVG wordmark cleanly inside the flourish frame when present
        has_svg_mark = page.evaluate("() => Boolean(document.querySelector('.svg-wordmark--front'))")
        if has_svg_mark:
            bbox_w = page.evaluate("() => document.querySelector('.svg-wordmark--front').getBBox().width")
            if bbox_w > 0:
                cur_fs = page.evaluate(
                    "() => parseFloat(getComputedStyle(document.querySelector('.svg-wordmark--front')).fontSize)"
                )
                scale_fs = cur_fs * (svg_wordmark_target / bbox_w)
                page.evaluate(
                    "(fs) => { document.querySelectorAll('.svg-wordmark').forEach(el => el.style.fontSize = fs + 'px'); }",
                    scale_fs,
                )

        fonts = page.evaluate("() => [...document.fonts].map(f => `${f.family} ${f.style} ${f.weight}: ${f.status}`)")
        print("Loaded fonts:", fonts)
        page.screenshot(path=str(out_abs))
        browser.close()

    print(f"Saved: {out_abs} ({width * scale}x{height * scale})")


def main() -> None:
    ap = argparse.ArgumentParser(description="Render an Undertone HTML poster at 2x retina via Playwright.")
    ap.add_argument("--html", required=True, type=Path, help="Input poster HTML path")
    ap.add_argument("--output", "-o", required=True, type=Path, help="Output PNG path")
    ap.add_argument("--width", type=int, default=900, help="CSS viewport width (default: 900)")
    ap.add_argument("--height", type=int, default=1200, help="CSS viewport height (default: 1200)")
    ap.add_argument("--scale", type=int, default=2, help="Device scale factor (default: 2)")
    args = ap.parse_args()
    render_poster(args.html, args.output, width=args.width, height=args.height, scale=args.scale)


if __name__ == "__main__":
    main()
