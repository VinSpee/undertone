/* SPDX-License-Identifier: GPL-3.0-only
 * PALETTE — boot, animated four-ink run-off, failed-start report, and UBOOT rescue screens in Option 1 Four-Ink Paint
 * Run-Off style (0 B extra bitmap flash, 0 B static RAM). Included after px_usb.h and before base/loop.h. */
#pragma once
#include "ui_sprite.h"

/* a start: Black Ink ground + Undertone credit. safe == 0 sets the stage for pl_boot_anim() inside the 600 ms boot hold;
 * safe == 1 draws the settled muted-rescue wordmark and SAFE MODE notice directly. */
static void pl_boot_show(int safe)
{
    const uint32_t bx = (240u - SP_PALETTE_BOOT.w) / 2u, by = 48u;
    lcd_rect(0, 0, 240, 240, UI_BG);
    ft_box(0, 20, 240, "UNDERTONE", &FT_SM, UI_DIM, UI_BG, 1);
    lcd_rect(104, 38, 32, 1, UI_OFF);
    if (!safe) return;
    ui_sprite4(bx, by, &SP_PALETTE_BOOT, SP_PALETTE_PAL_RES);
    ft_box(0, 118, 240, OP_VERSION " SAFE MODE", &FT_SM, SP_PALETTE_PAL_COL[6], UI_BG, 1);
    ft_box(0, 142, 240, "EFFECTS OFF FOR THIS START", &FT_SM, UI_TXT, UI_BG, 1);
}

/* dry stencil stamp + staggered four-ink splash & gravity run-off inside the ~600 ms boot hold */
static void pl_boot_anim(void)
{
    const uint32_t bx = (240u - SP_PALETTE_BOOT.w) / 2u, by = 48u;
    const uint16_t ink4[4] = { SP_PALETTE_PAL_COL[6], SP_PALETTE_PAL_COL[8], SP_PALETTE_PAL_COL[10], SP_PALETTE_PAL_COL[12] };
    uint16_t pal_dry[16], pal[16];
    for (int i = 0; i < 16; i++) pal_dry[i] = SP_PALETTE_PAL_COL[i];
    for (int i = 5; i <= 12; i++) pal_dry[i] = UI_BG;
    pal_dry[15] = UI_BG;

    /* 1. Dry Bone + Deep Teal stencil sweep across the 7 letters (rows 14..36) */
    static const uint32_t STAMP_X[5] = { 46, 86, 126, 166, 202 };
    uint32_t prev_x = 14u;
    for (int f = 0; f < 5; f++) {
        uint32_t nx = STAMP_X[f];
        ui_sprite4_sub(bx + prev_x, by + 14u, &SP_PALETTE_BOOT, prev_x, 14u, nx - prev_x, 22u, pal_dry);
        prev_x = nx;
        fm1_wdt_feed(); fm1_delay_ms(26);
    }

    /* 2. Staggered four-ink splash + gravity drips (Red -> Yellow -> Green -> Blue) + live 4-ink spectrum bar */
    static const uint32_t COL_X0[4] = {   0,  72, 122, 172 };
    static const uint32_t COL_X1[4] = {  72, 122, 172, 214 };
    static const uint32_t DRIP_H[4] = {   4,   8,  12,  16 };
    static const uint32_t SEG_W[4]  = {  10,  20,  29,  34 };
    static const int START_F[4]     = {   6,   8,  10,  12 };

    for (int f = 6; f <= 15; f++) {
        for (int i = 0; i < 16; i++) pal[i] = pal_dry[i];
        if (f >= START_F[0]) { pal[5] = SP_PALETTE_PAL_COL[5]; pal[6] = SP_PALETTE_PAL_COL[6]; pal[15] = SP_PALETTE_PAL_COL[15]; }
        if (f >= START_F[1]) { pal[7] = SP_PALETTE_PAL_COL[7]; pal[8] = SP_PALETTE_PAL_COL[8]; }
        if (f >= START_F[2]) { pal[9] = SP_PALETTE_PAL_COL[9]; pal[10] = SP_PALETTE_PAL_COL[10]; }
        if (f >= START_F[3]) { pal[11] = SP_PALETTE_PAL_COL[11]; pal[12] = SP_PALETTE_PAL_COL[12]; }

        for (int m = 0; m < 4; m++) {
            int age = f - START_F[m];
            if (age < 0 || age > 3) continue;
            uint32_t x0 = COL_X0[m], sw = COL_X1[m] - x0;
            if (age == 0) {
                ui_sprite4_sub(bx + x0, by, &SP_PALETTE_BOOT, x0, 0u, sw, 36u, pal);
                if (m == 1) ui_sprite4_sub(bx + 44u, by, &SP_PALETTE_BOOT, 44u, 0u, 18u, 14u, pal);
            }
            uint32_t dh = DRIP_H[age], prev_dh = age > 0 ? DRIP_H[age - 1] : 0u;
            ui_sprite4_sub(bx + x0, by + 36u + prev_dh, &SP_PALETTE_BOOT, x0, 36u + prev_dh, sw, dh - prev_dh, SP_PALETTE_PAL_COL);
            lcd_rect(48u + (uint32_t)m * 36u, 136, SEG_W[age], 3, ink4[m]);
        }
        if (f == 10) ft_box(0, 114, 240, OP_VERSION, &FT_SM, UI_DIM, UI_BG, 1);
        fm1_wdt_feed(); fm1_delay_ms(28);
    }

    /* 3. Hand-drawn bottom ink rule whips left-to-right catching the drips, then settled boot levels */
    static const uint32_t UL_X[3] = { 76, 150, 214 };
    uint32_t u_prev = 0u;
    for (int f = 0; f < 3; f++) {
        uint32_t un = UL_X[f];
        ui_sprite4_sub(bx + u_prev, by + 52u, &SP_PALETTE_BOOT, u_prev, 52u, un - u_prev, 4u, SP_PALETTE_PAL_COL);
        u_prev = un;
        if (f == 1) ft_box(0, 148, 240, "STARTING", &FT_SM, UI_TXT, UI_BG, 1);
        fm1_wdt_feed(); fm1_delay_ms(24);
    }
    ui_sprite4(bx, by, &SP_PALETTE_BOOT, SP_PALETTE_PAL_COL);
    {
        char l[40], h[9];
        l[0] = 0; b_str(l, "PWR "); b_num(l, op_pwr.vdc0); b_str(l, " "); b_num(l, op_pwr.sys0); b_str(l, " (BOOT LEVELS)");
        ft_box(0, 196, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
        l[0] = 0; b_str(l, "RST "); rst_names(l, op_pwr.rst); b_str(l, " PINR "); hex8(h, op_pwr.pinr); b_str(l, h + 6);
        ft_box(0, 214, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    }
    fm1_wdt_feed(); fm1_delay_ms(120);
}

/* failed start report: Character Red banner + Undertone Bone footer, zero leftover orange */
static void pl_boot_failed(uint32_t st, int crashed)
{
    char l[48], h[9];
    const uint16_t red = SP_PALETTE_PAL_COL[6];
    lcd_rect(0, 0, 240, 240, UI_BG);
    lcd_rect(0, 0, 240, 28, red);
    ft_box(0, 3, 240, "LAST START FAILED", &FT_MD, UI_BG, red, 1);
    ft_box(0, 34, 240, "THE EFFECTS ARE OFF FOR THIS START", &FT_SM, UI_TXT, UI_BG, 1);
    ft_box(0, 52, 240, "SWITCH OFF AND ON TO TRY AGAIN", &FT_SM, UI_TXT, UI_BG, 1);
    l[0] = 0; b_str(l, "STOPPED AT: "); b_str(l, ST_NAME[st]);
    ft_box(0, 78, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    if (!crashed) {
        l[0] = 0; b_str(l, "RESET BY: "); rst_names(l, op_pwr.rst);
        ft_box(0, 96, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    } else {
        l[0] = 0; b_str(l, "CRASH  PC "); hex8(h, fm1_crash.pc); b_str(l, h);
        ft_box(0, 96, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
        l[0] = 0; b_str(l, "RETS "); hex8(h, fm1_crash.rets); b_str(l, h); b_str(l, "  VEC "); b_num(l, fm1_crash.vec);
        ft_box(0, 114, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
        l[0] = 0; b_str(l, "UPTIME "); b_num(l, fm1_crash.uptime_ms); b_str(l, " MS  DBG "); hex8(h, fm1_crash.dbg); b_str(l, h);
        ft_box(0, 132, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    }
    l[0] = 0; b_str(l, "BLOCKS "); b_num(l, op_diag.blocks); b_str(l, "  LOAD "); b_num(l, op_diag.load);
    b_str(l, "%  PEAK "); b_num(l, op_diag.peak); b_str(l, "%");
    ft_box(0, 168, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    l[0] = 0; b_str(l, "NAN "); b_num(l, op_diag.nans); b_str(l, "  CPU1 "); b_num(l, op_diag.c1);
    b_str(l, "  LOOPS "); b_num(l, op_diag.loops);
    ft_box(0, 186, 240, l, &FT_SM, UI_DIM, UI_BG, 1);
    lcd_rect(0, 212, 240, 28, UI_TXT);
    ft_box(0, 218, 240, "PHOTO THIS FOR A BUG REPORT", &FT_SM, UI_BG, UI_TXT, 1);
}

/* USB rescue mode: same Option 1 bitmap with muted rescue palette (0 extra flash) */
static void pl_uboot_show(void)
{
    lcd_rect(0, 0, 240, 240, UI_BG);
    ft_box(0, 20, 240, "UNDERTONE", &FT_SM, UI_DIM, UI_BG, 1);
    lcd_rect(104, 38, 32, 1, UI_OFF);
    ui_sprite4((240u - SP_PALETTE_BOOT.w) / 2u, 48, &SP_PALETTE_BOOT, SP_PALETTE_PAL_RES);
    ft_box(0, 122, 240, "UBOOT", &FT_MD, UI_TXT, UI_BG, 1);
    ft_box(0, 152, 240, "RESCUE MODE OVER USB", &FT_SM, UI_DIM, UI_BG, 1);
}
