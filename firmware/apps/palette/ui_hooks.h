/* SPDX-License-Identifier: GPL-3.0-only
 * PALETTE — the screens the base firmware would draw, which PALETTE draws itself in its Option 1 Four-Ink Paint Run-Off
 * design (ui_boot.h, ui_sprite.h). Included before base/diag.h and px_usb.h so every hook name is visible. */
#pragma once
static void pl_boot_show(int safe);
static void pl_boot_anim(void);
static void pl_boot_failed(uint32_t st, int crashed);
static void pl_uboot_show(void);
#define OP_BOOT_SCREEN  pl_boot_show
#define OP_BOOT_ANIM    pl_boot_anim
#define OP_BOOT_FAILED  pl_boot_failed
#define OP_UBOOT_SCREEN pl_uboot_show
