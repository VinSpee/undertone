/* SPDX-License-Identifier: GPL-3.0-only
 * PALETTE, the app itself (docs/PALETTE.md): its presets, its screen, and what the controls, MIDI and its own editor
 * requests do. The pedal's file (palette.c) and the simulator (`node tools/op.mjs sim --app palette`) both include it,
 * after the base firmware's parts it uses. Its sound is engine.c.
 *
 * What a control does (app_turn, app_button, app_master: base/input.h). The mechanisms are the reference instrument's
 * where this pedal's one knob allows (docs/PALETTE-CONTROLS-REFERENCE.md):
 *   AMP MOD DLY CAB     Character, Movement, Diffusion, Texture. A press selects the module: its page, the knob its
 *                       AMOUNT. Pressed again: its next effect, and its five effects are listed for a moment.
 *                       Held 0.6 s: the module off and on
 *   the knob            the selected line's value; turned quickly, in steps of 5
 *   PUSH                the next line (AMOUNT, then the module's other knobs); held 0.8 s: SAVE the sound to its slot
 *   HOME                the sound's page: PRESET, MIX, LEVEL, TEMPO. It also leaves ORDER and PRESETS
 *   FX                  ORDER: then the four module buttons, pressed in the order the chain is to have; the fourth
 *                       press sets it. FX again leaves the order as it was. In ORDER, with the right footswitch held,
 *                       a module's button chooses whether bypass leaves that module on (a dual bypass)
 *   the right footswitch   bypass and engage (when it comes up); held 0.7 s: PRESETS, and held again: back
 *   the left footswitch    TAP: the time between two taps is a quarter note
 *   in PRESETS          the footswitches step to the slot before and after that holds a sound, the knob goes through
 *                       every slot, AMP MOD DLY CAB go to the four banks of twenty, PUSH leaves
 *   REV                 TAP as well; held 0.8 s: free time
 *   MASTER              the volume
 * MIDI (app_midi: base/midi.h), the reference instrument's map:
 *   Program Change 0..79 a preset; Control Change 64..79 the sixteen knob functions (engine.h's order);
 *   16..19 a module's effect (0..109 in five steps, from 110: off); 103..106 a module off (below 64) and on;
 *   91 bypass (below 64) and engage; 92 the same in three steps: below 32 every module bypassed, below 64 bypass
 *   as the footswitch does it, else engaged; 84 the filter style (low-pass, tilt, high-pass); 93 a tap; the clock's
 *   tempo while a clock runs.
 * Its own editor requests (app_editor: base/product.h), protocol 1, beside INFO. A value is 0..127:
 *   5 STATE      -> slot, flags (bit 0 the sound differs from its slot's, 1 the slot was saved, 2 bypass, 3 the MIDI
 *                   clock sets the tempo), page, line, then the sound: its name (12), knob (16), fx (4), order (4), on,
 *                   style, tempo (low 7 bits, the bits above), the modules bypass leaves on (bit m), the mode (0 play,
 *                   1 ORDER, 2 PRESETS)
 *   6 SET f v..  -> f, 0 taken or 1 refused. f 0..15 a knob = v (0..100); 16..19 a module's effect = v; 20..23 a
 *                   module off / on; 24 the filter style; 25 the tempo = v + 128 * v2 (0: free); 26 bypass (0 engaged,
 *                   1 as the footswitch, 2 every module); 27 the order = v v2 v3 v4; 28 the modules bypass leaves on
 *   7 PRESET k   -> k: slot k is loaded
 *   8 SAVE       -> 0 saved, 1 not
 *   9 NAME k     -> k, flags (bit 0 the slot holds a sound, bit 1 it was saved), its name
 *   10 RENAME c.. -> the sound's name is those characters (11 at most); answered as STATE is
 *   11 LOAD      -> the load in % (127 at most), its peak since the sound last changed, the blocks that came late
 *                   (low 7 bits, the bits above), the blocks that reached the output's knee (the same), the NaNs,
 *                   1 when the base bypassed an overload
 * The screen's last line shows the first three: DSP, PEAK, LATE.
 */
#pragma once
#include "engine.h"

#define AP_NSLOT 80u
#define AP_NFACT 20u                            /* the slots with a factory sound */
#define AP_MAGIC 0x544C4150u                    /* "PALT": this app's data in flash (base/store.h) */
#define AP_VER   1u                             /* its format: a change of ap_store_t gets the next number, and app_init reads the old */
typedef struct { char name[12]; pl_sound_t s; } ap_preset_t;                                  /* 40 bytes */
typedef struct { uint8_t last, pad, saved[AP_NSLOT / 8u]; ap_preset_t slot[AP_NSLOT]; } ap_store_t;   /* what the flash keeps */
typedef char ap_size_check[sizeof(ap_preset_t) == 40 && sizeof(ap_store_t) <= BS_MAX ? 1 : -1];

enum { AP_C = 1, AP_M = 2, AP_D = 4, AP_T = 8 };   /* a sound's `on` bits */
/* the knobs in engine.h's order; the four EFFECT VOLs and OUTPUT LEVEL neutral */
#define AP_K(tilt, ac, rate, am, time, ad, mix, at, sens, dm, dd) {tilt, ac, rate, am, time, ad, mix, at, sens, 50, dm, 50, dd, 50, 50, 50}
#define AP_ORD {0, 1, 2, 3}
static const ap_preset_t AP_FACTORY[AP_NFACT] = {
    {"CLEAN ROOM",  {AP_K(55, 40, 50, 50, 25, 30, 100, 50, 50, 0, 0),   {PL_SWEETEN, PL_DOUBLER, PL_SPACE, PL_FILTER},      AP_ORD, AP_C | AP_D, 0, 0}},
    {"WARM DRIVE",  {AP_K(50, 45, 50, 50, 20, 25, 100, 50, 50, 0, 10),  {PL_DRIVE, PL_DOUBLER, PL_CASCADE, PL_FILTER},      AP_ORD, AP_C | AP_D, 0, 0}},
    {"WIDE DOUBLE", {AP_K(50, 50, 30, 60, 50, 50, 100, 35, 50, 20, 0),  {PL_SWEETEN, PL_DOUBLER, PL_SPACE, PL_SQUASH},      AP_ORD, AP_M | AP_T, 0, 0}},
    {"TAPE ECHO",   {AP_K(50, 50, 50, 50, 55, 45, 100, 25, 50, 0, 30),  {PL_SWEETEN, PL_VIBRATO, PL_REELS, PL_CASSETTE},    AP_ORD, AP_D | AP_T, 0, 0}},
    {"BIG SPACE",   {AP_K(55, 35, 35, 20, 85, 55, 100, 50, 50, 30, 30), {PL_SWEETEN, PL_VIBRATO, PL_SPACE, PL_FILTER},      AP_ORD, AP_C | AP_M | AP_D, 0, 0}},
    {"FUZZ WALL",   {AP_K(55, 60, 50, 50, 60, 35, 100, 50, 50, 0, 20),  {PL_FUZZ, PL_PHASER, PL_SPACE, PL_FILTER},          AP_ORD, AP_C | AP_D, 0, 0}},
    {"HOWLER",      {AP_K(60, 55, 30, 40, 45, 35, 100, 50, 50, 20, 20), {PL_HOWL, PL_PHASER, PL_CASCADE, PL_FILTER},        AP_ORD, AP_C | AP_M | AP_D, 0, 0}},
    {"SLOW SWELL",  {AP_K(50, 60, 50, 50, 75, 50, 100, 50, 50, 0, 40),  {PL_SWELL, PL_VIBRATO, PL_SPACE, PL_FILTER},        AP_ORD, AP_C | AP_D, 0, 0}},
    {"PHASE 12",    {AP_K(50, 50, 35, 100, 50, 50, 100, 30, 50, 15, 0), {PL_DRIVE, PL_PHASER, PL_SPACE, PL_SQUASH},         AP_ORD, AP_M | AP_T, 0, 0}},
    {"TREM CHOP",   {AP_K(50, 25, 65, 90, 50, 50, 100, 50, 50, 0, 0),   {PL_DRIVE, PL_TREMOLO, PL_SPACE, PL_FILTER},        AP_ORD, AP_C | AP_M, 0, 0}},
    {"OCTAVE UP",   {AP_K(50, 50, 100, 45, 40, 30, 100, 50, 50, 0, 0),  {PL_DRIVE, PL_PITCH, PL_CASCADE, PL_FILTER},        AP_ORD, AP_M | AP_D, 0, 0}},
    {"SUB DRIFT",   {AP_K(50, 50, 0, 50, 50, 50, 100, 60, 50, 60, 0),   {PL_DRIVE, PL_PITCH, PL_SPACE, PL_FILTER},          AP_ORD, AP_M | AP_T, PL_LP_STYLE, 0}},
    {"COLLAGE",     {AP_K(50, 50, 40, 40, 60, 70, 100, 50, 50, 20, 40), {PL_DRIVE, PL_DOUBLER, PL_COLLAGE, PL_FILTER},      AP_ORD, AP_M | AP_D, 0, 0}},
    {"BACKWARDS",   {AP_K(50, 50, 40, 25, 50, 70, 100, 50, 50, 30, 30), {PL_DRIVE, PL_VIBRATO, PL_REVERSE, PL_FILTER},      AP_ORD, AP_M | AP_D, 0, 0}},
    {"WORN TAPE",   {AP_K(45, 35, 50, 50, 50, 50, 100, 70, 50, 0, 0),   {PL_SWEETEN, PL_VIBRATO, PL_REELS, PL_CASSETTE},    AP_ORD, AP_C | AP_T, 0, 0}},
    {"BAD MOTOR",   {AP_K(50, 50, 50, 50, 45, 40, 100, 55, 50, 0, 50),  {PL_DRIVE, PL_VIBRATO, PL_REELS, PL_BROKEN},        AP_ORD, AP_D | AP_T, 0, 0}},
    {"BAD SIGNAL",  {AP_K(50, 50, 50, 50, 40, 35, 100, 60, 50, 0, 20),  {PL_DRIVE, PL_VIBRATO, PL_CASCADE, PL_INTERF},      AP_ORD, AP_D | AP_T, 0, 0}},
    {"ECHO>FUZZ",   {AP_K(50, 45, 50, 50, 50, 40, 100, 50, 50, 0, 20),  {PL_FUZZ, PL_PHASER, PL_CASCADE, PL_FILTER},        {2, 0, 1, 3}, AP_C | AP_D, 0, 0}},
    {"SPACE>TREM",  {AP_K(50, 50, 60, 75, 70, 60, 100, 50, 50, 20, 20), {PL_DRIVE, PL_TREMOLO, PL_SPACE, PL_FILTER},        {2, 1, 0, 3}, AP_M | AP_D, 0, 0}},
    {"FULL CHAIN",  {AP_K(50, 40, 50, 45, 60, 40, 100, 40, 50, 20, 30), {PL_DRIVE, PL_PHASER, PL_REELS, PL_CASSETTE},       AP_ORD, AP_C | AP_M | AP_D | AP_T, 0, 120}},
};
static const char *const AP_MOD[PL_NMOD] = {"CHARACTER", "MOVEMENT", "DIFFUSION", "TEXTURE"};
static const char *const AP_FX[PL_NMOD][PL_NFX] = {
    {"DRIVE", "SWEETEN", "FUZZ", "HOWL", "SWELL"}, {"DOUBLER", "VIBRATO", "PHASER", "TREMOLO", "PITCH"},
    {"CASCADE", "REELS", "SPACE", "COLLAGE", "REVERSE"}, {"FILTER", "SQUASH", "CASSETTE", "BROKEN", "INTERFERENCE"},
};
static const char *const AP_STYLE[PL_NSTYLE] = {"TILT", "LOW-PASS", "HIGH-PASS"};
static const uint16_t AP_COL[PL_NMOD] = {0xF986, 0xFE60, 0x4F0B, 0x3D5F};   /* red, yellow, green, blue */

/* a page's lines: the sound's page, then a page a module. What the knob changes on each */
enum { AP_L_NONE, AP_L_PRESET, AP_L_TEMPO, AP_L_FX, AP_L_STYLE, AP_L_KNOB };
typedef struct { const char *name; uint8_t kind, knob; } ap_line_t;
#define AP_NLINE 5u
static const ap_line_t AP_LINES[1u + PL_NMOD][AP_NLINE] = {
    {{"PRESET", AP_L_PRESET, 0}, {"MIX", AP_L_KNOB, PL_K_MIX}, {"LEVEL", AP_L_KNOB, PL_K_LEVEL}, {"TEMPO", AP_L_TEMPO, 0}},
    {{"EFFECT", AP_L_FX, 0}, {"AMOUNT", AP_L_KNOB, PL_K_AMT_CHAR}, {"TILT", AP_L_KNOB, PL_K_TILT}, {"SENSITIVITY", AP_L_KNOB, PL_K_SENS}, {"VOLUME", AP_L_KNOB, PL_K_VOL_CHAR}},
    {{"EFFECT", AP_L_FX, 0}, {"AMOUNT", AP_L_KNOB, PL_K_AMT_MOVE}, {"RATE", AP_L_KNOB, PL_K_RATE}, {"DRIFT", AP_L_KNOB, PL_K_DRIFT_MOVE}, {"VOLUME", AP_L_KNOB, PL_K_VOL_MOVE}},
    {{"EFFECT", AP_L_FX, 0}, {"AMOUNT", AP_L_KNOB, PL_K_AMT_DIFF}, {"TIME", AP_L_KNOB, PL_K_TIME}, {"DRIFT", AP_L_KNOB, PL_K_DRIFT_DIFF}, {"VOLUME", AP_L_KNOB, PL_K_VOL_DIFF}},
    {{"EFFECT", AP_L_FX, 0}, {"AMOUNT", AP_L_KNOB, PL_K_AMT_TEXT}, {"STYLE", AP_L_STYLE, 0}, {"VOLUME", AP_L_KNOB, PL_K_VOL_TEXT}},
};

static pl_engine_t ap_eng OP_POOL;              /* the engine, in the POOL region (memory.ld) */
static ap_store_t ap_st;
static ap_preset_t ap_now;                      /* the sound that plays */
enum { AP_PLAY, AP_ORDER, AP_PRESETS };         /* what the module buttons, the footswitches and the lines are for */
static uint32_t ap_slot, ap_page, ap_line, ap_mode;   /* ap_page: 0 the sound's, 1 + m module m's */
static uint32_t ap_bypass;                      /* 0 engaged; 1 bypassed as the footswitch does it; 2 every module bypassed */
static uint8_t ap_pick[PL_NMOD];                /* ORDER: the modules pressed so far, ap_npick of them */
static uint32_t ap_npick, ap_list_ms;           /* ap_list_ms: the module's five effects are listed until then */
static uint32_t ap_eat;                         /* buttons (bit b) whose press ORDER or PRESETS took: what follows of it is dropped */
static uint32_t ap_clock_q, ap_clock_ms;        /* the MIDI clock's quarter note in ms (0: no clock runs), its last clock */
static uint32_t ap_tap_ms, ap_tap_ok;           /* the last tap */
static uint32_t ap_note_ms;                     /* a word in the status line's place until then */
static const char *ap_note_s;
static midi_tempo_t ap_clk;

/* ---- the sound ---- */
static void app_sound(const float *in, float *out) { pl_run(&ap_eng, in, out); }   /* in the I2S interrupt (base/audio_plain.h) */
static void app_sound_reset(void) { pl_reset(&ap_eng); }
#define AP_KEEP(s) ((uint32_t)(s)->on >> 4)     /* the modules a bypass leaves on (bit m): none, and bypass is the whole pedal's */
/* module m sounds now: it is on, and no bypass has it */
static int ap_sounds(uint32_t m)
{
    const pl_sound_t *s = &ap_now.s;
    if (!((s->on >> m) & 1u)) return 0;
    return ap_bypass == 0u || (ap_bypass == 1u && ((AP_KEEP(s) >> m) & 1u));
}
static uint32_t ap_quarter(void) { return ap_clock_q ? ap_clock_q : ap_now.s.tempo ? 60000u / ap_now.s.tempo : 0u; }
/* the sound, the tempo or bypass changed: the engine's numbers are made here, and handed over between two blocks. The
 * engine makes the change without a step (engine.h). jump: the knobs are another sound's (another preset, another
 * filter style): the engine then blends each module that keeps its effect. A knob that moves, from the pedal, MIDI or
 * the editor, is not a jump: a controller swept quickly would otherwise hold the module at its input */
static void ap_apply(int jump)
{
    pl_coef_t c;
    pl_sound_t s = ap_now.s;
    int all = ap_bypass != 0u;
    if (ap_bypass == 1u && AP_KEEP(&s)) { s.on &= (uint8_t)(AP_KEEP(&s) | 0xF0u); all = 0; }   /* a dual bypass: those modules stay on */
    pl_coefs(&s, ap_quarter(), all, &c);
    c.hard = (uint8_t)(jump != 0);
    fm1_irq_mask(FM1_IRQ_ALNK0);
    pl_commit(&ap_eng, &c);
    fm1_irq_unmask(FM1_IRQ_ALNK0);
    a_peak = 0;                                 /* (the peak shown is this sound's, the change itself included) */
}
static void ap_say(const char *s) { ap_note_s = s; ap_note_ms = 1500u; }
static int ap_saved(uint32_t k) { return (ap_st.saved[k / 8u] >> (k % 8u)) & 1u; }
static int ap_used(uint32_t k) { return k < AP_NFACT || ap_saved(k); }
static void ap_slot_get(uint32_t k, ap_preset_t *p)     /* slot k's sound: the saved one, else its factory one, else an empty one */
{
    if (ap_saved(k)) { *p = ap_st.slot[k]; return; }
    if (k < AP_NFACT) { *p = AP_FACTORY[k]; return; }
    memset(p, 0, sizeof *p);
    memcpy(p->name, "EMPTY", 5);
    pl_default(&p->s);
}
static int ap_dirty(void) { ap_preset_t ref; ap_slot_get(ap_slot, &ref); return memcmp(&ref, &ap_now, sizeof ap_now) != 0; }
static void ap_load(uint32_t k)
{
    ap_slot = k;
    ap_slot_get(k, &ap_now);
    ap_apply(1);
}
static void ap_step_preset(int dd)              /* the footswitches: the next slot that holds a sound */
{
    uint32_t k = ap_slot;
    do k = (k + (dd > 0 ? 1u : AP_NSLOT - 1u)) % AP_NSLOT; while (!ap_used(k) && k != ap_slot);
    ap_load(k);
}
static int ap_save(void)
{
    if (!memcmp(ap_now.name, "EMPTY", 6)) {     /* an empty slot's first sound: named after its slot */
        memcpy(ap_now.name, "USER ", 5);
        ap_now.name[5] = (char)('0' + (ap_slot + 1u) / 10u); ap_now.name[6] = (char)('0' + (ap_slot + 1u) % 10u); ap_now.name[7] = 0;
    }
    const ap_preset_t was = ap_st.slot[ap_slot];
    const uint8_t bits = ap_st.saved[ap_slot / 8u], last = ap_st.last;
    ap_st.slot[ap_slot] = ap_now; ap_st.saved[ap_slot / 8u] |= (uint8_t)(1u << (ap_slot % 8u)); ap_st.last = (uint8_t)ap_slot;
    const int rc = bs_save(AP_MAGIC, AP_VER, &ap_st, sizeof ap_st);
    if (rc) { ap_st.slot[ap_slot] = was; ap_st.saved[ap_slot / 8u] = bits; ap_st.last = last; }   /* (not in the flash: not saved) */
    ap_say(rc ? "SAVE FAILED" : "SAVED");
    return rc;
}
/* one field of the sound, as MIDI, the editor and the controls set it (the editor's SET numbers); 0 = taken */
enum { AP_F_FX = 16, AP_F_ON = 20, AP_F_STYLE = 24, AP_F_TEMPO, AP_F_BYPASS, AP_F_ORDER, AP_F_KEEP };
static int ap_set(uint32_t f, uint32_t v)
{
    pl_sound_t *s = &ap_now.s;
    int jump = 0;
    if (f < PL_NKNOB) s->knob[f] = (uint8_t)(v > 100u ? 100u : v);
    else if (f < AP_F_FX + PL_NMOD) { if (v >= PL_NFX) return 1; s->fx[f - AP_F_FX] = (uint8_t)v; s->on |= (uint8_t)(1u << (f - AP_F_FX)); }
    else if (f < AP_F_ON + PL_NMOD) s->on = (uint8_t)((s->on & ~(1u << (f - AP_F_ON))) | (v ? 1u << (f - AP_F_ON) : 0u));
    else if (f == AP_F_STYLE) { if (v >= PL_NSTYLE) return 1; s->style = (uint8_t)v; jump = 1; }
    else if (f == AP_F_TEMPO) s->tempo = (uint16_t)(v == 0u ? 0u : v < PL_TEMPO_MIN ? PL_TEMPO_MIN : v > PL_TEMPO_MAX ? PL_TEMPO_MAX : v);
    else if (f == AP_F_BYPASS) { if (v > 2u) return 1; ap_bypass = v; }
    else if (f == AP_F_KEEP) { if (v > 15u) return 1; s->on = (uint8_t)((s->on & 15u) | v << 4); }
    else return 1;
    ap_apply(jump);
    return 0;
}
static void ap_tap(uint32_t ms)                 /* a tap at time ms: with the tap before it, a quarter note (200 ms .. 2 s) */
{
    const uint32_t dt = ms - ap_tap_ms;
    if (ap_tap_ok && dt >= 200u && dt <= 2000u) ap_set(AP_F_TEMPO, (60000u + dt / 2u) / dt);
    ap_tap_ms = ms; ap_tap_ok = 1;
}
static void ap_order_pick(uint32_t m)           /* ORDER: module m is the next of the chain; the fourth one sets the order */
{
    for (uint32_t k = 0; k < ap_npick; k++) if (ap_pick[k] == m) return;   /* (it has its place already) */
    ap_pick[ap_npick++] = (uint8_t)m;
    if (ap_npick < PL_NMOD) return;
    for (uint32_t k = 0; k < PL_NMOD; k++) ap_now.s.order[k] = ap_pick[k];
    ap_mode = AP_PLAY;
    ap_say("THE ORDER IS SET");
    ap_apply(0);
}

/* ---- the controls (base/input.h) ---- */
static const uint16_t AP_HOLD[IN_N] = { [IN_PUSH] = 800, [IN_REV] = 800, [IN_FSUP] = 700,
                                        [IN_AMP] = 600, [IN_MOD] = 600, [IN_DLY] = 600, [IN_CAB] = 600 };
static const uint8_t AP_BTN_MOD[IN_N] = { [IN_AMP] = 1u + PL_CHAR, [IN_MOD] = 1u + PL_MOVE, [IN_DLY] = 1u + PL_DIFF, [IN_CAB] = 1u + PL_TEXT };
static void app_turn(int dd, int fast)
{
    const ap_line_t *ln = &AP_LINES[ap_page][ap_line];
    const int step = dd * (fast ? 5 : 1);
    pl_sound_t *s = &ap_now.s;
    if (ap_mode == AP_ORDER) return;
    if (ap_mode == AP_PRESETS) { ap_load((ap_slot + (dd > 0 ? 1u : AP_NSLOT - 1u)) % AP_NSLOT); return; }
    ap_list_ms = 0;
    switch (ln->kind) {
    case AP_L_KNOB: { const int v = (int)s->knob[ln->knob] + step; ap_set(ln->knob, (uint32_t)(v < 0 ? 0 : v)); break; }
    case AP_L_PRESET: ap_load((ap_slot + (dd > 0 ? 1u : AP_NSLOT - 1u)) % AP_NSLOT); break;
    case AP_L_TEMPO: { const int v = (int)(s->tempo ? s->tempo : PL_TEMPO_MIN - 1u) + step; ap_set(AP_F_TEMPO, v < (int)PL_TEMPO_MIN ? 0u : (uint32_t)v); break; }
    case AP_L_FX: ap_set(AP_F_FX + ap_page - 1u, (s->fx[ap_page - 1u] + (dd > 0 ? 1u : PL_NFX - 1u)) % PL_NFX); break;
    case AP_L_STYLE: { const int v = (int)s->style + dd; if (v >= 0) ap_set(AP_F_STYLE, (uint32_t)v); break; }
    default: break;
    }
}
static void app_button(uint32_t b, uint32_t ev, uint32_t held)
{
    const uint32_t pg = AP_BTN_MOD[b], bit = 1u << b;
    /* a press that ORDER or PRESETS took is theirs to its end, also when the mode ends under it (the fourth press of
     * ORDER must not go on to select its module, nor the footswitch held in ORDER go on to bypass) */
    if (ev == IN_DOWN) ap_eat = (ap_eat & ~bit) | ((pg && ap_mode != AP_PLAY) || (b == IN_FSUP && ap_mode == AP_ORDER) ? bit : 0u);
    else if (ap_eat & bit) return;
    if (pg) {                                   /* a module's button */
        const uint32_t m = pg - 1u;
        if (ap_mode == AP_ORDER) {
            if (ev != IN_DOWN) return;
            if (held & (1u << IN_FSUP)) { ap_now.s.on ^= (uint8_t)(16u << m); ap_apply(0); }   /* bypass leaves it on, or not */
            else ap_order_pick(m);
        } else if (ap_mode == AP_PRESETS) {
            if (ev == IN_DOWN) ap_load(m * 20u + ap_slot % 20u);                     /* the same place in bank m */
        } else if (ev == IN_HOLD) ap_set(AP_F_ON + m, !((ap_now.s.on >> m) & 1u));
        else if (ev == IN_CLICK && ap_page == pg) { ap_set(AP_F_FX + m, (ap_now.s.fx[m] + 1u) % PL_NFX); ap_list_ms = 1500u; }
        else if (ev == IN_CLICK) { ap_page = pg; ap_line = 1; ap_list_ms = 0; }  /* selected: its page, on AMOUNT */
        return;
    }
    if (b == IN_FSUP) {                         /* the right footswitch (in ORDER it is only held, for the dual bypass) */
        if (ev == IN_HOLD && ap_mode != AP_ORDER) ap_mode = ap_mode == AP_PRESETS ? AP_PLAY : AP_PRESETS;
        else if (ev == IN_CLICK && ap_mode == AP_PRESETS) ap_step_preset(1);
        else if (ev == IN_CLICK && ap_mode == AP_PLAY) ap_set(AP_F_BYPASS, !ap_bypass);
        return;
    }
    if (b == IN_FSDN) {                         /* the left footswitch */
        if (ev == IN_DOWN) { if (ap_mode == AP_PRESETS) ap_step_preset(-1); else ap_tap(ms_now()); }
        return;
    }
    if (b == IN_PUSH && ev == IN_HOLD && ap_mode == AP_PLAY) ap_save();
    if (b == IN_PUSH && ev == IN_CLICK) {
        if (ap_mode != AP_PLAY) ap_mode = AP_PLAY;
        else { ap_list_ms = 0; ap_line++; if (ap_line >= AP_NLINE || !AP_LINES[ap_page][ap_line].name) ap_line = 0; }
    }
    if (b == IN_REV && ev == IN_HOLD) { ap_tap_ok = 0; ap_set(AP_F_TEMPO, 0); }
    if (ev != IN_DOWN) return;
    if (b == IN_HOME) { ap_mode = AP_PLAY; ap_page = 0; ap_line = 0; ap_list_ms = 0; }
    if (b == IN_FX && ap_mode != AP_PRESETS) { ap_mode = ap_mode == AP_ORDER ? AP_PLAY : AP_ORDER; ap_npick = 0; }
    if (b == IN_REV) ap_tap(ms_now());
}
static void app_master(uint32_t vol) { audio_volume(vol); }

/* ---- the MIDI map (base/midi.h) ---- */
static void app_midi(const midi_msg_t *m, uint32_t ms)
{
    const uint32_t v = ((uint32_t)m->d2 * 100u + 63u) / 127u;      /* 0..127 -> 0..100 */
    switch (m->type) {
    case MIDI_PC: if (m->d1 < AP_NSLOT) ap_load(m->d1); break;
    case MIDI_CC:
        if (m->d1 >= 64u && m->d1 < 64u + PL_NKNOB) ap_set(m->d1 - 64u, v);
        else if (m->d1 >= 16u && m->d1 < 16u + PL_NMOD) { if (m->d2 >= 110u) ap_set(AP_F_ON + m->d1 - 16u, 0); else ap_set(AP_F_FX + m->d1 - 16u, m->d2 / 22u); }
        else if (m->d1 >= 103u && m->d1 < 103u + PL_NMOD) ap_set(AP_F_ON + m->d1 - 103u, m->d2 >= 64u);
        else if (m->d1 == 91u) ap_set(AP_F_BYPASS, m->d2 < 64u);
        else if (m->d1 == 92u) ap_set(AP_F_BYPASS, m->d2 < 32u ? 2u : m->d2 < 64u ? 1u : 0u);
        else if (m->d1 == 84u) ap_set(AP_F_STYLE, m->d2 < 44u ? PL_LP_STYLE : m->d2 < 88u ? PL_TILT_STYLE : PL_HP_STYLE);
        else if (m->d1 == 93u) ap_tap(ms);
        break;
    case MIDI_CLOCK: {
        const uint32_t q = midi_tempo(&ap_clk, ms);
        ap_clock_ms = ms;
        if (q && q != ap_clock_q) { ap_clock_q = q; ap_apply(0); }
        break;
    }
    case MIDI_START: midi_tempo_reset(&ap_clk); break;
    case MIDI_STOP: midi_tempo_reset(&ap_clk); if (ap_clock_q) { ap_clock_q = 0; ap_apply(0); } break;
    }
}

/* ---- its own editor requests (base/product.h) ---- */
static void ap_ed_state(uint32_t cmd)
{
    const pl_sound_t *s = &ap_now.s;
    ed_begin(cmd);
    ed_b(ap_slot); ed_b((ap_dirty() ? 1u : 0u) | (ap_saved(ap_slot) ? 2u : 0u) | (ap_bypass ? 4u : 0u) | (ap_clock_q ? 8u : 0u));
    ed_b(ap_page); ed_b(ap_line);
    for (uint32_t i = 0; i < sizeof ap_now.name; i++) ed_b((uint8_t)ap_now.name[i]);
    for (uint32_t i = 0; i < PL_NKNOB; i++) ed_b(s->knob[i]);
    for (uint32_t i = 0; i < PL_NMOD; i++) ed_b(s->fx[i]);
    for (uint32_t i = 0; i < PL_NMOD; i++) ed_b(s->order[i]);
    ed_b(s->on & 15u); ed_b(s->style); ed_b(s->tempo & 127u); ed_b(s->tempo >> 7); ed_b(AP_KEEP(s)); ed_b(ap_mode);
    ed_send();
}
static void app_editor(uint32_t cmd, const uint8_t *a, uint32_t n)
{
    if (cmd == 5u) ap_ed_state(cmd);
    else if (cmd == 6u && n >= 2u) {
        int rc = 1;
        if (a[0] == AP_F_ORDER) {
            pl_sound_t t = ap_now.s;
            for (uint32_t i = 0; i < PL_NMOD && n >= 5u; i++) t.order[i] = a[1u + i];
            if (n >= 5u && pl_sound_ok(&t)) { ap_now.s = t; ap_apply(0); rc = 0; }
        } else rc = ap_set(a[0], a[0] == AP_F_TEMPO && n >= 3u ? a[1] + 128u * a[2] : a[1]);
        ed_begin(cmd); ed_b(a[0]); ed_b((uint32_t)rc); ed_send();
    } else if (cmd == 7u && n >= 1u && a[0] < AP_NSLOT) {
        ap_load(a[0]);
        ed_begin(cmd); ed_b(a[0]); ed_send();
    } else if (cmd == 8u) {
        const int rc = ap_save();
        ed_begin(cmd); ed_b(rc ? 1u : 0u); ed_send();
    } else if (cmd == 9u && n >= 1u && a[0] < AP_NSLOT) {
        ap_preset_t p;
        ap_slot_get(a[0], &p);
        ed_begin(cmd); ed_b(a[0]); ed_b((ap_used(a[0]) ? 1u : 0u) | (ap_saved(a[0]) ? 2u : 0u)); ed_str(p.name, 11); ed_send();
    } else if (cmd == 10u) {
        uint32_t i = 0;
        for (; i < n && i < 11u && a[i] >= 32u && a[i] <= 126u; i++) ap_now.name[i] = (char)a[i];
        for (; i < sizeof ap_now.name; i++) ap_now.name[i] = 0;
        ap_ed_state(cmd);
    } else if (cmd == 11u) {
        const uint32_t late = a_xrun > 16383u ? 16383u : a_xrun, clip = a_clip > 16383u ? 16383u : a_clip;
        ed_begin(cmd);
        ed_b(a_load > 127u ? 127u : a_load); ed_b(a_peak > 127u ? 127u : a_peak);
        ed_b(late & 127u); ed_b(late >> 7); ed_b(clip & 127u); ed_b(clip >> 7);
        ed_b(a_nan_count > 127u ? 127u : a_nan_count); ed_b(a_bypass);
        ed_send();
    }
}

/* ---- the screen: the preset, four tiles in the chain's order, five rows, a status line. The rows are the page's
 * lines; for a moment after an effect change the module's five effects; in ORDER what to press; in PRESETS the slots
 * around the loaded one. Only what changed is drawn again ---- */
static uint32_t ap_hash(uint32_t h, const char *s) { while (*s) h = h * 31u + (uint8_t)*s++; return h * 31u + 7u; }
static void ap_value(char *l, const ap_line_t *ln)      /* a line's value, as text */
{
    const pl_sound_t *s = &ap_now.s;
    l[0] = 0;
    switch (ln->kind) {
    case AP_L_KNOB: b_num(l, s->knob[ln->knob]); break;
    case AP_L_PRESET: b_num(l, ap_slot + 1u); b_str(l, " / "); b_num(l, AP_NSLOT); break;
    case AP_L_TEMPO:
        if (ap_clock_q) { b_str(l, "CLOCK "); b_num(l, (60000u + ap_clock_q / 2u) / ap_clock_q); }
        else if (s->tempo) { b_num(l, s->tempo); b_str(l, " BPM"); }
        else b_str(l, "FREE");
        break;
    case AP_L_FX: b_str(l, AP_FX[ap_page - 1u][s->fx[ap_page - 1u]]); break;
    case AP_L_STYLE: b_str(l, AP_STYLE[s->style]); break;
    default: break;
    }
}
enum { AP_R_PLAIN, AP_R_LIT, AP_R_DIM };
static int ap_row(uint32_t k, char *left, char *right)     /* row k's two texts (right: none, and left has the whole row) */
{
    const pl_sound_t *s = &ap_now.s;
    left[0] = right[0] = 0;
    if (ap_mode == AP_ORDER) {
        static const char *const T[AP_NLINE] = {"PRESS AMP MOD DLY CAB", "IN THE ORDER YOU WANT", "", "WITH THE RIGHT FOOTSWITCH", "HELD: BYPASS LEAVES IT ON"};
        b_str(left, T[k]);
        return k < 2u ? AP_R_PLAIN : AP_R_DIM;
    }
    if (ap_mode == AP_PRESETS) {                /* five slots, the loaded one in the middle; its bank's letter */
        const uint32_t slot = (ap_slot + AP_NSLOT + k - 2u) % AP_NSLOT;
        ap_preset_t p;
        ap_slot_get(slot, &p);
        b_num(left, slot + 1u); b_str(left, "  "); b_str(left, k == 2u ? ap_now.name : p.name);
        right[0] = (char)('A' + slot / 20u); right[1] = 0;
        return k == 2u ? AP_R_LIT : ap_used(slot) ? AP_R_PLAIN : AP_R_DIM;
    }
    if (ap_list_ms && ap_page) {                /* the module's five effects, the one it runs lit */
        b_str(left, AP_FX[ap_page - 1u][k]);
        return k == s->fx[ap_page - 1u] ? AP_R_LIT : AP_R_DIM;
    }
    if (AP_LINES[ap_page][k].name) b_str(left, AP_LINES[ap_page][k].name);
    ap_value(right, &AP_LINES[ap_page][k]);
    return k == ap_line ? AP_R_LIT : AP_R_PLAIN;
}
static void ap_draw(uint32_t now)
{
    static uint32_t seen[12], t_status, t_last, drawn;
    const pl_sound_t *s = &ap_now.s;
    char l[48], r[24];
    uint8_t show[PL_NMOD];
    uint32_t h, k, n = 0;
    if (!drawn) { drawn = 1; for (k = 0; k < 12u; k++) seen[k] = ~0u; }
    {
        const uint32_t dt = now - t_last;
        ap_note_ms = ap_note_ms > dt ? ap_note_ms - dt : 0u; ap_list_ms = ap_list_ms > dt ? ap_list_ms - dt : 0u;
        t_last = now;
    }
    /* the preset: inverted Bone slot pill, left-aligned name, crisp dirty square */
    {
        const uint32_t dirty = (uint32_t)(ap_dirty() != 0);
        h = ap_hash((ap_slot << 2) | (dirty << 1) | (ap_bypass != 0u), ap_now.name);
        if (h != seen[0]) {
            char sn[4]; sn[0] = (char)('0' + (ap_slot + 1u) / 10u); sn[1] = (char)('0' + (ap_slot + 1u) % 10u); sn[2] = 0;
            const uint16_t pbg = ap_bypass ? UI_PANEL : UI_TXT, pfg = ap_bypass ? UI_DIM : UI_BG;
            seen[0] = h;
            lcd_rect(0, 0, 240, 24, UI_BG);
            ui_rbox(6, 3, 28, 18, 3, pbg, UI_BG);
            ft_box(8, 4, 24, sn, &FT_SM, pfg, pbg, 1);
            ft_box(40, 1, 184, ap_now.name, &FT_MD, ap_bypass ? UI_DIM : UI_TXT, UI_BG, 0);
            if (dirty) lcd_rect(228, 9, 6, 6, ap_bypass ? UI_DIM : UI_TXT);
        }
    }
    /* a tile a module, in the chain's order; in ORDER the modules pressed so far first, numbered, then the others */
    if (ap_mode == AP_ORDER) for (k = 0; k < ap_npick; k++) show[n++] = ap_pick[k];
    for (k = 0; k < PL_NMOD; k++) {
        uint32_t placed = 0;
        for (uint32_t i = 0; i < n && ap_mode == AP_ORDER; i++) if (show[i] == s->order[k]) placed = 1;
        if (!placed && n < PL_NMOD) show[n++] = s->order[k];
    }
    /* live 2 px chain-order 4-ink spectrum rule directly under the header */
    {
        uint32_t bh = (uint32_t)ap_mode;
        for (k = 0; k < PL_NMOD; k++) {
            const uint32_t m = show[k], on = ap_mode == AP_ORDER ? k < ap_npick : (uint32_t)ap_sounds(m);
            bh = bh * 37u + (m << 1) + on;
        }
        if (bh != seen[11]) {
            seen[11] = bh;
            for (k = 0; k < PL_NMOD; k++) {
                const uint32_t m = show[k], on = ap_mode == AP_ORDER ? k < ap_npick : (uint32_t)ap_sounds(m);
                lcd_rect(k * 60u, 24, 58, 2, on ? AP_COL[m] : UI_OFF);
                lcd_rect(k * 60u + 58u, 24, 2, 2, UI_BG);
            }
        }
    }
    for (k = 0; k < PL_NMOD; k++) {
        const uint32_t m = show[k], order = ap_mode == AP_ORDER, on = order ? k < ap_npick : (uint32_t)ap_sounds(m);
        const uint32_t sel = !order && ap_mode == AP_PLAY && ap_page == 1u + m, keep = (AP_KEEP(s) >> m) & 1u, y = 29u + 26u * k;
        const uint32_t amt = s->knob[PL_K_AMT(m)];
        const uint16_t ink = AP_COL[m];
        const uint16_t bg = sel ? ink : UI_PANEL, fg = sel ? UI_BG : on ? UI_TXT : UI_DIM;
        l[0] = r[0] = 0;
        if (order) { b_str(l, keep ? "STAYS ON" : AP_FX[m][s->fx[m]]); if (k < ap_npick) b_num(r, k + 1u); }
        else { b_str(l, AP_FX[m][s->fx[m]]); if (on) b_num(r, amt); else b_str(r, (s->on >> m) & 1u ? "BYP" : "OFF"); }
        h = ap_hash(ap_hash(m | on << 2 | sel << 3 | order << 4 | amt << 6, l), r);
        if (h == seen[1u + k]) continue;
        seen[1u + k] = h;
        lcd_rect(0, y, 6, 24, on || sel ? ink : UI_OFF);
        lcd_rect(6, y, 234, 21, bg);
        ft_box(12, y + 3u, 88, AP_MOD[m], &FT_SM, sel ? UI_BG : on ? ink : UI_DIM, bg, 0);
        ft_box(100, y + 3u, 108, l, &FT_SM, fg, bg, 0);
        ft_box(208, y + 3u, 28, r, &FT_SM, fg, bg, 2);
        if (order) {
            lcd_rect(6, y + 21u, 234, 3, on ? ink : UI_OFF);
        } else {
            const uint32_t bw = on ? (amt * 234u + 50u) / 100u : 0u;
            const uint16_t bar_fg = sel ? UI_TXT : ink, bar_bg = sel ? UI_BG : UI_OFF;
            if (bw) lcd_rect(6, y + 21u, bw, 3, bar_fg);
            if (bw < 234u) lcd_rect(6u + bw, y + 21u, 234u - bw, 3, bar_bg);
        }
    }
    const uint16_t row_hi = (ap_mode == AP_PLAY && ap_page >= 1u && ap_page <= PL_NMOD) ? AP_COL[ap_page - 1u] : UI_TXT;
    for (k = 0; k < AP_NLINE; k++) {            /* the five rows; highlighted in active module ink, or Undertone Bone on Home/Presets */
        const int kind = ap_row(k, l, r);
        const uint32_t y = 136u + 17u * k;
        const uint16_t bg = kind == AP_R_LIT ? row_hi : UI_BG, fg = kind == AP_R_LIT ? UI_BG : kind == AP_R_DIM ? UI_DIM : UI_TXT;
        h = ap_hash(ap_hash((uint32_t)kind | ap_mode << 2 | (ap_list_ms ? 16u : 0u) | ((uint32_t)row_hi << 8), l), r);
        if (h == seen[5u + k]) continue;
        seen[5u + k] = h;
        lcd_rect(0, y, 6, 15, bg); lcd_rect(234, y, 6, 15, bg);
        if (!r[0]) ft_box(6, y, 228, l, &FT_SM, fg, bg, 0);
        else {
            ft_box(6, y, 124, l, &FT_SM, kind == AP_R_PLAIN && ap_mode == AP_PLAY ? UI_DIM : fg, bg, 0);
            ft_box(130, y, 104, r, &FT_SM, fg, bg, 2);
        }
    }
    if (now - t_status >= 250u || seen[10] == ~0u) {   /* four times a second: a note, the mode, or the load, its peak, the late blocks */
        const uint32_t crit = (uint32_t)(a_bypass != 0u || base_safe != 0u);
        const uint32_t loud = (uint32_t)(ap_note_ms || ap_bypass || ap_mode != AP_PLAY || crit);
        t_status = now ? now : 1u;
        l[0] = 0;
        if (ap_note_ms) b_str(l, ap_note_s);
        else if (base_safe) b_str(l, "SAFE MODE: THE GUITAR AS IT IS");
        else if (a_bypass) b_str(l, "OVERLOAD: THE GUITAR AS IT IS");
        else if (ap_mode == AP_ORDER) { b_str(l, "ORDER: "); b_num(l, ap_npick); b_str(l, " OF 4    FX: LEAVE"); }
        else if (ap_mode == AP_PRESETS) b_str(l, "PRESETS   HOLD RIGHT: BACK");
        else if (ap_bypass == 1u && (AP_KEEP(s) & s->on)) b_str(l, "BYPASS: SOME MODULES STAY ON");
        else if (ap_bypass) b_str(l, "BYPASS");
        else { b_str(l, "DSP "); b_num(l, a_load); b_str(l, "%  PEAK "); b_num(l, a_peak); b_str(l, "%  LATE "); b_num(l, a_xrun); }
        h = ap_hash(loud | (crit << 1), l);
        if (h != seen[10]) {
            seen[10] = h;
            const uint16_t fbg = crit ? AP_COL[0] : loud ? UI_TXT : UI_BG;
            const uint16_t ffg = loud ? UI_BG : UI_DIM;
            lcd_rect(0, 222, 240, 1, loud ? fbg : UI_OFF);
            lcd_rect(0, 223, 240, 1, fbg);
            ft_box(0, 224, 240, l, &FT_SM, ffg, fbg, 1);
            lcd_rect(0, 239, 240, 1, fbg);
        }
    }
}

/* ---- the start and the main loop (palette.c's app_main, the simulator's) ---- */
static int ap_name_ok(const char *n)
{
    if (n[11]) return 0;
    for (uint32_t i = 0; i < 11u && n[i]; i++) if (n[i] < 32 || n[i] > 126) return 0;
    return 1;
}
static void app_init(void)                      /* after base_begin(): the saved sounds, the slot to start on. Interrupts off */
{
    static ap_store_t t;
    pl_coef_t c;
    uint32_t len = 0, ver = 0, k;
    int ok = bs_load(AP_MAGIC, &t, sizeof t, &len, &ver) && ver == AP_VER && len == sizeof t && t.last < AP_NSLOT;
    for (k = 0; ok && k < AP_NSLOT; k++)        /* what the flash held is checked like anything from outside */
        if (((t.saved[k / 8u] >> (k % 8u)) & 1u) && (!pl_sound_ok(&t.slot[k].s) || !ap_name_ok(t.slot[k].name))) ok = 0;
    if (ok) ap_st = t;
    ap_slot = ap_used(ap_st.last) ? ap_st.last : 0u;
    ap_slot_get(ap_slot, &ap_now);
    pl_coefs(&ap_now.s, ap_quarter(), 0, &c);   /* (the POOL region is not zeroed: the engine is set, then cleared) */
    pl_commit(&ap_eng, &c);
    pl_reset(&ap_eng);
    in_start(AP_HOLD);
    lcd_rect(0, 0, 240, 240, UI_BG);
}
static void app_step(uint32_t now)              /* every main-loop pass, after base_loop(now) */
{
    in_poll(now);
    /* the clock stopped (a clock can be newer than `now`, which was read before this pass took it: a signed difference) */
    if (ap_clock_q && (int32_t)(now - ap_clock_ms) > 500) { ap_clock_q = 0; midi_tempo_reset(&ap_clk); ap_apply(0); }
    ap_draw(now);
}
