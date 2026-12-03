#!/usr/bin/env python3
"""Separate an FA-007 illustration into strictly pure Undertone spot inks (zero gray).

Reads an input image, optionally crops to an illustration region, upsamples 2x with
Lanczos for smooth pen curves, and emits a transparent RGBA PNG containing strictly
pure #0b0b0a Black ink, #c4f542 Electric Lime, and (optionally) #00747a Deep Teal.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter


def separate_inks(
    src: Path,
    dst: Path,
    *,
    crop_box: tuple[int, int, int, int] | None = None,
    scale: int = 2,
    keep_teal: bool = True,
    pad: int = 10,
) -> None:
    im = Image.open(src).convert("RGB")
    arr = np.array(im)

    if crop_box is not None:
        x0, y0, x1, y1 = crop_box
        crop = arr[y0:y1, x0:x1, :].copy()
    else:
        crop = arr.copy()

    # Sample background paper tone from the outer corners
    corners = np.concatenate(
        [
            crop[:24, :24].reshape(-1, 3),
            crop[:24, -24:].reshape(-1, 3),
            crop[-24:, :24].reshape(-1, 3),
            crop[-24:, -24:].reshape(-1, 3),
        ],
        axis=0,
    )
    bg = np.median(corners, axis=0)

    # Tightly trim empty paper margins
    dist_max = np.max(np.abs(crop.astype(np.float32) - bg), axis=2)
    ys, xs = np.where(dist_max > 28)
    if ys.size == 0:
        raise SystemExit("No non-background pixels found in input image.")
    ty0 = max(0, int(ys.min()) - pad)
    ty1 = min(crop.shape[0], int(ys.max()) + pad)
    tx0 = max(0, int(xs.min()) - pad)
    tx1 = min(crop.shape[1], int(xs.max()) + pad)
    tight = Image.fromarray(crop[ty0:ty1, tx0:tx1, :])

    # Upsample before thresholding so fine dip-pen strokes stay smooth at print resolution
    w2, h2 = tight.width * scale, tight.height * scale
    up = tight.resize((w2, h2), Image.Resampling.LANCZOS) if scale != 1 else tight
    rgb = np.array(up, dtype=np.float32)
    r, g, b = rgb[:, :, 0], rgb[:, :, 1], rgb[:, :, 2]

    lum = 0.299 * r + 0.587 * g + 0.114 * b
    blur_radius = max(3, int(round(3.5 * scale)))
    local_mean = np.array(
        Image.fromarray(np.clip(lum, 0, 255).astype(np.uint8)).filter(ImageFilter.BoxBlur(blur_radius)),
        dtype=np.float32,
    )
    stroke_contrast = local_mean - lum
    green_excess = g - b

    # Plate 1: Electric Lime (#c4f542)
    is_lime = (green_excess > 34.0) & (r > 125.0) & (g > 160.0) & (lum > 115.0)

    # Plate 2: Pure Black Ink (#0b0b0a) — dark ink + sharp thin pen strokes (drops flat gray washes)
    is_dark_ink = (lum < 92.0) & (~is_lime)
    is_fine_stroke = (lum < 155.0) & (stroke_contrast >= 28.0) & (~is_lime) & (green_excess < 30.0)
    is_black = is_dark_ink | is_fine_stroke

    # Plate 3: Optional Deep Teal (#00747a) hardware accent
    if keep_teal:
        is_teal = (~is_black) & (~is_lime) & ((b - r) > 22.0) & ((g - r) > 22.0) & (lum < 215.0)
    else:
        is_teal = np.zeros_like(is_black)

    out = np.zeros((h2, w2, 4), dtype=np.uint8)
    out[is_lime] = [196, 245, 66, 255]  # #c4f542
    if keep_teal:
        out[is_teal] = [0, 116, 122, 255]  # #00747a
    out[is_black] = [11, 11, 10, 255]  # #0b0b0a

    dst.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(out, mode="RGBA").save(dst)

    vis_rgb = out[out[:, :, 3] > 0][:, :3]
    unique_cols = np.unique(vis_rgb.reshape(-1, 3), axis=0).tolist()
    print(f"Saved: {dst} ({w2}x{h2})")
    print(f"Unique visible RGB inks: {unique_cols}")
    print(
        f"Pixels - black: {int(is_black.sum())}, lime: {int(is_lime.sum())}, "
        f"teal: {int(is_teal.sum())}, transparent: {int((out[:, :, 3] == 0).sum())}"
    )


def parse_crop(raw: str | None) -> tuple[int, int, int, int] | None:
    if not raw:
        return None
    parts = [int(p.strip()) for p in raw.split(",")]
    if len(parts) != 4:
        raise argparse.ArgumentTypeError("--crop must be x0,y0,x1,y1")
    return parts[0], parts[1], parts[2], parts[3]


def main() -> None:
    ap = argparse.ArgumentParser(description="Separate an FA-007 illustration into pure Undertone spot inks (zero gray).")
    ap.add_argument("--input", "-i", required=True, type=Path, help="Input raster image path")
    ap.add_argument("--output", "-o", required=True, type=Path, help="Output transparent RGBA PNG path")
    ap.add_argument("--crop", type=parse_crop, default=None, help="Optional crop box x0,y0,x1,y1 before trimming")
    ap.add_argument("--scale", type=int, default=2, help="Upsample factor before separation (default: 2)")
    ap.add_argument("--no-teal", action="store_true", help="Drop Deep Teal plate (strictly Black + Electric Lime)")
    ap.add_argument("--pad", type=int, default=10, help="Trim padding in source pixels (default: 10)")
    args = ap.parse_args()
    separate_inks(
        args.input,
        args.output,
        crop_box=args.crop,
        scale=args.scale,
        keep_teal=not args.no_teal,
        pad=args.pad,
    )


if __name__ == "__main__":
    main()
