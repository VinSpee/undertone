/* SPDX-License-Identifier: GPL-3.0-only
 * Gamut — the screens of a start, of a crash and of the USB rescue mode, in Gamut's design: the mark, small letters, and
 * a fault in amber with its sign, never in red. The base firmware draws them through ui_hooks.h's names: a start and the
 * report of one that failed (base/boot_screens.h), a crash (base/diag.h), the rescue mode (px_usb.h). After ui.h.
 */
#pragma once
#include "ui_sprite.h"

/* a start: Undertone credit + Option 4 GAMÜT Amp Grille badge. safe == 0 paints the cold power-on frame for
 * ui_boot_anim() to warm up inside the 600 ms boot hold; safe == 1 draws the settled safe-mode screen directly. */
static void ui_boot_show(int safe)
{
    const uint32_t bx = (240u - SP_GAMUT_BOOT.w) / 2u, by = 52u;
    lcd_rect(0, 0, 240, 240, C_GROUND);
    ft_box(0, 22, 240, "undertone", &GF_MS, C_LABEL, C_GROUND, 1);
    lcd_rect(104, 39, 32, 1, C_RIM);
    if (safe) {
        char l[40];
        ui_sprite4(bx, by, &SP_GAMUT_BOOT, SP_GAMUT_PAL_OFF);
        l[0] = 0; b_str(l, OP_VERSION); b_str(l, " safe mode");
        ui_box(0, 110, 240, l, &GF_MS, C_AMBER, C_GROUND, 1 | UI_LC);
        return;
    }
    uint16_t pal[16];
    const uint16_t c_ink = 0x0841u;
    for (int i = 0; i < 16; i++) pal[i] = SP_GAMUT_PAL_LIT[i];
    pal[3] = C_RIM; pal[14] = ft_mix(C_RIM, c_ink, 7);
    for (int i = 4; i <= 6; i++) pal[i] = ft_mix(SP_GAMUT_PAL_LIT[i], c_ink, 3);
    for (int i = 7; i <= 10; i++) pal[i] = c_ink;
    for (int i = 11; i <= 13; i++) pal[i] = SP_GAMUT_PAL_OFF[i];
    ui_sprite4(bx, by, &SP_GAMUT_BOOT, pal);
}
/* tube warm-up & pilot lamp ignition inside the 600 ms boot hold (17 waits, 0 B extra flash, 0 B static RAM) */
static void ui_boot_anim(void)
{
    const uint32_t bx = (240u - SP_GAMUT_BOOT.w) / 2u, by = 52u;
    const uint16_t c_ink = 0x0841u, c_lamp_bloom = 0x8F70u;
    uint16_t pal[16];
    char l[80], h[9];
    static const uint8_t BONE_CURVE[6]  = { 5, 8, 11, 13, 15, 15 };
    static const uint8_t AMBER_CURVE[6] = { 1, 3,  6, 10, 13, 15 };
    static const uint8_t HOLE_CURVE[6]  = { 3, 6,  9, 12, 15, 15 };
    static const uint32_t READY_W[6]    = { 6, 16, 26, 36, 34, 32 };

    for (int f = 0; f < 6; f++) {
        fm1_wdt_feed(); fm1_delay_ms(30);
        uint32_t tb = BONE_CURVE[f], ta = AMBER_CURVE[f], th = HOLE_CURVE[f];
        for (int i = 0; i < 16; i++) pal[i] = SP_GAMUT_PAL_LIT[i];
        pal[3] = ft_mix(SP_GAMUT_PAL_LIT[3], C_RIM, th);
        pal[14] = ft_mix(SP_GAMUT_PAL_LIT[14], c_ink, th);
        for (int i = 4; i <= 6; i++) pal[i] = ft_mix(SP_GAMUT_PAL_LIT[i], c_ink, tb);
        for (int i = 7; i <= 10; i++) pal[i] = ft_mix(SP_GAMUT_PAL_LIT[i], c_ink, ta);
        for (int i = 11; i <= 13; i++) pal[i] = SP_GAMUT_PAL_OFF[i];
        ui_sprite4_sub(bx + 10u, by, &SP_GAMUT_BOOT, 10u, 0u, SP_GAMUT_BOOT.w - 20u, SP_GAMUT_BOOT.h, pal);
    }
    /* pilot lamp ignition: 1-frame phosphor bloom, then settle to exact C_LAMP */
    for (int i = 0; i < 16; i++) pal[i] = SP_GAMUT_PAL_LIT[i];
    pal[13] = c_lamp_bloom; pal[12] = ft_mix(c_lamp_bloom, c_ink, 11); pal[11] = ft_mix(c_lamp_bloom, c_ink, 6);
    ui_sprite4(bx, by, &SP_GAMUT_BOOT, pal);
    fm1_wdt_feed(); fm1_delay_ms(35);

    pal[13] = ft_mix(c_lamp_bloom, SP_GAMUT_PAL_LIT[13], 7); pal[12] = ft_mix(pal[13], c_ink, 11);
    ui_sprite4_sub(bx, by, &SP_GAMUT_BOOT, 0u, 0u, 52u, SP_GAMUT_BOOT.h, pal);
    fm1_wdt_feed(); fm1_delay_ms(30);

    ui_sprite4_sub(bx, by, &SP_GAMUT_BOOT, 0u, 0u, 52u, SP_GAMUT_BOOT.h, SP_GAMUT_PAL_LIT);
    l[0] = 0; b_str(l, OP_VERSION);
#if OP_BLE_TEST
    b_str(l, " ble test");
#endif
    ui_box(0, 110, 240, l, &GF_MS, C_LABEL, C_GROUND, 1 | UI_LC);
    fm1_wdt_feed(); fm1_delay_ms(35);

    ft_box(0, 134, 240, "starting", &GF_LB, C_HOUSING, C_GROUND, 1);
    fm1_wdt_feed(); fm1_delay_ms(30);

    for (int f = 0; f < 6; f++) {
        uint32_t w = READY_W[f], x = 120u - w / 2u;
        lcd_rect(96, 155, x - 96u, 2, C_GROUND);
        lcd_rect(x, 155, w, 2, C_LAMP);
        lcd_rect(x + w, 155, 144u - (x + w), 2, C_GROUND);
        fm1_wdt_feed(); fm1_delay_ms(25);
    }
    l[0] = 0; b_str(l, "pwr "); b_num(l, op_pwr.vdc0); b_str(l, " "); b_num(l, op_pwr.sys0); b_str(l, " (boot levels)");
    ft_box(0, 200, 240, l, &GF_MS, C_LABEL, C_GROUND, 1);
    l[0] = 0; b_str(l, "rst "); rst_names(l, op_pwr.rst); ui_lower(l); b_str(l, " pinr "); hex8(h, op_pwr.pinr); b_str(l, h + 6);
    ft_box(0, 216, 240, l, ft_width(&GF_MS, l) <= 240u ? &GF_MS : &GF_LB, C_LABEL, C_GROUND, 1);
    fm1_wdt_feed(); fm1_delay_ms(140);
}
/* a line of the report: its label in grey, its value in housing, the values in one column unless one is too long for it */
#define BF_Y0 78u                      /* the report's 1st line of figures; ten lines at most, BF_DY apart, end above the footer */
#define BF_DY 14u
static void ui_fail_row(uint32_t i, const char *label, const char *v)
{
    uint32_t y = BF_Y0 + i * BF_DY, vx = ft_width(&GF_MS, v) <= 132u ? 104u : 18u + ft_width(&GF_MS, label);
    ft_box(10, y, vx - 10u, label, &GF_MS, C_LABEL, C_GROUND, 0);
    ft_box(vx, y, 236u - vx, v, &GF_MS, C_HOUSING, C_GROUND, 0);
}
/* the report of a start that did not finish (st: where it stopped) or that crashed: what happened and what to do first,
 * then the figures a bug report needs, shown for 12 s */
static void ui_boot_failed(uint32_t st, int crashed)
{
    char l[80], h[9];
    uint32_t i = 0;
    lcd_rect(0, 0, 240, 240, C_GROUND);
    lcd_rect(0, 0, 240, 30, C_AMBER);
    ui_warn(10, 9, C_GRAPHITE, C_AMBER);
    ft_box(30, 4, 204, "last start failed", &GF_TX, C_GRAPHITE, C_AMBER, 0);
    ft_box(10, 35, 224, "the effects are off for this start", &GF_LB, C_HOUSING, C_GROUND, 0);
    ft_box(10, 52, 224, "switch off and on to try again", &GF_LB, C_HOUSING, C_GROUND, 0);
    lcd_rect(10, 72, 220, 1, C_RIM);
    l[0] = 0; b_str(l, ST_NAME[st]); ui_lower(l); ui_fail_row(i++, "stopped at", l);
    if (!crashed) { l[0] = 0; rst_names(l, op_pwr.rst); ui_lower(l); ui_fail_row(i++, "reset by", l); }
    else {
        hex8(h, fm1_crash.pc); ui_fail_row(i++, "crash pc", h);
        l[0] = 0; hex8(h, fm1_crash.rets); b_str(l, h); b_str(l, "  "); b_num(l, fm1_crash.vec); ui_fail_row(i++, "rets  vec", l);
#ifdef OP_RAM_CODE
        hex8(h, (uint32_t)(uintptr_t)OP_RAM_CODE); ui_fail_row(i++, "dsp code", h);
#endif
        l[0] = 0; b_num(l, fm1_crash.uptime_ms); b_str(l, " ms"); ui_fail_row(i++, "uptime", l);
        hex8(h, fm1_crash.dbg); ui_fail_row(i++, "dbg", h);
    }
    l[0] = 0; b_num(l, op_diag.blocks); ui_fail_row(i++, "blocks", l);
    l[0] = 0; b_num(l, op_diag.load); b_str(l, "%  "); b_num(l, op_diag.peak); b_str(l, "%"); ui_fail_row(i++, "load  peak", l);
    l[0] = 0; b_num(l, op_diag.nans); b_str(l, "  "); b_num(l, op_diag.c1); ui_fail_row(i++, "nan  cpu1", l);
    l[0] = 0; b_num(l, op_diag.loops); ui_fail_row(i++, "loops", l);
    lcd_rect(0, F_Y, 240, 240u - F_Y, C_PLATE);
    ft_box(0, F_TY, 240, "photograph this for a bug report", &GF_LB, C_AMBER, C_PLATE, 1);
}
/* a crash, from the fault handler: the 8 x 8 face and plain rectangles only, graphite on amber, then the pedal restarts */
static void ui_fault_show(const fm1_crash_t *c)
{
    static const char *const NAME[5] = {"vec", "pc", "rets", "dbg", "emu"};
    const uint32_t v[5] = {c->vec, c->pc, c->rets, c->dbg, c->emu};
    char h[9];
    lcd_rect(0, 0, 240, 240, C_AMBER);
    ui_warn(8, 11, C_GRAPHITE, C_AMBER);
    lcd_text(28, 8, "crash", C_GRAPHITE, C_AMBER, 2);
    for (uint32_t i = 0; i < 5u; i++) {
        hex8(h, v[i]);
        lcd_text(8, 40u + i * 16u, NAME[i], C_GRAPHITE, C_AMBER, 1); lcd_text(64, 40u + i * 16u, h, C_GRAPHITE, C_AMBER, 1);
    }
    lcd_text(8, 136, "photograph this screen", C_GRAPHITE, C_AMBER, 1);
    lcd_text(8, 152, "the pedal restarts", C_GRAPHITE, C_AMBER, 1);
}
/* the chip's USB rescue mode (the installer's soft key): same Option 4 bitmap with unlit rescue palette (0 extra flash) */
static void ui_uboot_show(void)
{
    lcd_rect(0, 0, 240, 240, C_GROUND);
    ft_box(0, 22, 240, "undertone", &GF_MS, C_LABEL, C_GROUND, 1);
    lcd_rect(104, 39, 32, 1, C_RIM);
    ui_sprite4((240u - SP_GAMUT_BOOT.w) / 2u, 52, &SP_GAMUT_BOOT, SP_GAMUT_PAL_OFF);
    ft_box(0, 116, 240, "uboot", &GF_TX, C_HOUSING, C_GROUND, 1);
    ft_box(0, 144, 240, "rescue mode over usb", &GF_LB, C_LABEL, C_GROUND, 1);
}
