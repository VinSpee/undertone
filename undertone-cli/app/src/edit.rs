// SPDX-License-Identifier: GPL-3.0-only
//! The editor's screens: sound, presets, models and cabinets, and MIDI. The window only draws what the pedal holds (`View`,
//! from `editwork.rs`) and sends what the person does; everything that reaches the pedal is `undertone_editor`'s.
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use rune::tok::{TextStyle, type_};
use rune::{Color, Drag, El, Phase, ScrollSpec, TextEdit, col, el, row, text, text_input};
use undertone_editor::midimap;
use undertone_editor::session::Write;

use crate::editwork::{Cmd, Update, View};
use crate::{BODY, Look, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Sound,
    Presets,
    Models,
    Midi,
}

const TABS: [(Tab, &str, &str); 4] = [
    (Tab::Sound, "sound", "Sound"),
    (Tab::Presets, "presets", "Presets"),
    (Tab::Models, "models", "Models"),
    (Tab::Midi, "midi", "MIDI"),
];

#[derive(Debug, PartialEq)]
pub enum Stage {
    /// Reading the pedal: how far along.
    Opening(f64),
    Ready,
    /// The editor ended, and why.
    Gone(String),
}

pub struct Edit {
    pub tab: Tab,
    pub stage: Stage,
    pub view: Option<View>,
    /// The write the person is asked about, and the words of the question.
    pub asking: Option<(Write, String)>,
    /// What the pedal is being written with, and how far along.
    pub working: Option<(String, f64)>,
    pub notice: Option<String>,
    pub path: TextEdit,
    pub name: TextEdit,
    /// A slot the person chose to play while the sound has changes that are not saved.
    pub leaving: Option<u8>,
    pub to: Sender<Cmd>,
}

impl Edit {
    pub fn new(to: Sender<Cmd>) -> Edit {
        Edit {
            tab: Tab::Sound,
            stage: Stage::Opening(0.0),
            view: None,
            asking: None,
            working: None,
            notice: None,
            path: TextEdit::new(""),
            name: TextEdit::new(""),
            leaving: None,
            to,
        }
    }

    fn send(&self, c: Cmd) {
        let _ = self.to.send(c);
    }

    /// What the pedal's thread says.
    pub fn apply(&mut self, u: Update) {
        match u {
            Update::Progress(p) => self.stage = Stage::Opening(p),
            Update::Ready(v) => {
                self.name = TextEdit::new(v.state.preset.name.clone());
                self.view = Some(*v);
                self.stage = Stage::Ready;
            }
            Update::View(v) => {
                if self
                    .view
                    .as_ref()
                    .is_none_or(|o| o.state.preset.name != v.state.preset.name)
                {
                    self.name = TextEdit::new(v.state.preset.name.clone());
                }
                self.view = Some(*v);
            }
            Update::Notice(n) => self.notice = Some(n),
            Update::Asking(w, q) => {
                self.notice = None;
                self.asking = Some((w, q));
            }
            Update::Working(w) => self.working = w,
            Update::Closed(why) => self.stage = Stage::Gone(why),
        }
    }

    /// A setting dragged or stepped: shown at once, sent to the pedal, and the pedal's answer follows.
    pub fn param(&mut self, b: u8, k: u8, v: u8) {
        if let Some(view) = &mut self.view
            && let Some(p) = view
                .state
                .preset
                .p
                .get_mut(usize::from(b))
                .and_then(|r| r.get_mut(usize::from(k)))
        {
            *p = v;
            view.state.dirty = true;
        }
        self.send(Cmd::Param(b, k, v));
    }

    fn ask(&mut self, w: Write) {
        self.notice = None;
        self.send(Cmd::Ask(w));
    }

    pub fn files(&mut self, files: &[PathBuf]) {
        if let Some(f) = files.first() {
            self.notice = None;
            self.send(Cmd::Import(f.clone(), None));
        }
    }

    fn play(&mut self, slot: u8) {
        if self.view.as_ref().is_some_and(|v| v.state.dirty) {
            self.leaving = Some(slot);
        } else {
            self.send(Cmd::Select(slot));
        }
    }
}

// ---- drawing

fn btn(l: &Look, key: impl Into<String>, label: &str, f: impl Fn(&mut State) + 'static) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .radius(7.0)
        .center_y()
        .border(1.0, l.line)
        .on_press(f)
        .child(text(label.to_string()).font(type_::LABEL).color(l.fg))
}

fn primary(l: &Look, key: impl Into<String>, label: &str, f: impl Fn(&mut State) + 'static) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(30.0)
        .px(14.0)
        .radius(7.0)
        .center_y()
        .fill(l.on_lamp)
        .on_press(f)
        .child(text(label.to_string()).font(TextStyle::new(13.0, 600.0)).color(l.ink))
}

fn small(l: &Look, t: impl Into<String>) -> El {
    text(t.into()).font(type_::LABEL).color(l.soft).wrap()
}

fn edit(s: &mut State, f: impl FnOnce(&mut crate::edit::Edit)) {
    if let Some(e) = &mut s.edit {
        f(e);
    }
}

fn dot(c: Color) -> El {
    el().size(10.0, 10.0).radius(5.0).fill(c)
}

const SLIDER: f32 = 220.0;

/// A setting 0..=100: drag the bar, or step it.
fn slider(l: &Look, b: u8, k: u8, v: u8) -> El {
    let fill = SLIDER * f32::from(v.min(100)) / 100.0;
    let bar = el()
        .key(format!("slider-{b}-{k}"))
        .role("slider")
        .label(format!("setting {k}, {v}"))
        .size(SLIDER, 22.0)
        .on_drag(move |s: &mut State, d: &mut Drag, _| {
            if d.phase != Phase::Up {
                let v = (d.x / d.w.max(1.0) * 100.0).round().clamp(0.0, 100.0) as u8;
                edit(s, |e| e.param(b, k, v));
            }
        })
        .child(el().size(SLIDER, 4.0).radius(2.0).absolute(0.0, 9.0).fill(l.line))
        .child(
            el().size(fill.max(0.0), 4.0)
                .radius(2.0)
                .absolute(0.0, 9.0)
                .fill(l.lamp),
        )
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .absolute((fill - 6.0).clamp(0.0, SLIDER - 12.0), 5.0)
                .fill(l.fg),
        );
    let step = |key: String, label: &'static str, d: i16| {
        btn(l, key, label, move |s: &mut State| {
            edit(s, |e| {
                let now = e
                    .view
                    .as_ref()
                    .and_then(|v| v.state.preset.p.get(usize::from(b)).and_then(|r| r.get(usize::from(k))))
                    .copied()
                    .unwrap_or(0);
                e.param(b, k, (i16::from(now) + d).clamp(0, 100) as u8);
            });
        })
    };
    row()
        .gap(8.0)
        .center_y()
        .child(step(format!("less-{b}-{k}"), "−", -1))
        .child(bar)
        .child(step(format!("more-{b}-{k}"), "+", 1))
}

fn sound(l: &Look, e: &Edit, v: &View) -> El {
    let st = &v.state;
    let q = &st.preset;
    let mut c = col().gap(14.0);
    let slot = format!("sound {:02}", u32::from(st.slot) + 1);
    c = c.child(
        row()
            .gap(10.0)
            .center_y()
            .child(
                text(q.name.clone())
                    .key("sound-name")
                    .font(TextStyle::new(20.0, 650.0))
                    .color(l.fg),
            )
            .child(small(
                l,
                if st.dirty {
                    format!("{slot}, changed and not saved")
                } else {
                    slot
                },
            ))
            .child(primary(l, "save-here", "save…", {
                let n = st.slot;
                move |s: &mut State| edit(s, |e| e.ask(Write::Save(n)))
            })),
    );
    c = c.child(
        row()
            .gap(8.0)
            .center_y()
            .child(
                el().key("name-field")
                    .w(220.0)
                    .px(10.0)
                    .py(5.0)
                    .radius(7.0)
                    .border(1.0, l.line)
                    .child(
                        text_input(&e.name, BODY)
                            .on_edit(|s: &mut State| &mut s.edit.as_mut().expect("editor open").name)
                            .on_submit(|s: &mut State, _| {
                                edit(s, |e| {
                                    let n = e.name.text.clone();
                                    e.send(Cmd::Name(n));
                                })
                            }),
                    ),
            )
            .child(btn(l, "rename", "rename", |s: &mut State| {
                edit(s, |e| {
                    let n = e.name.text.clone();
                    e.send(Cmd::Name(n));
                })
            })),
    );
    let counts: Vec<usize> = v.cat.blocks.iter().map(|bl| bl.types.len().max(1)).collect();
    for (i, &b) in q.order.iter().enumerate() {
        let bi = usize::from(b);
        let Some(block) = v.cat.blocks.get(bi) else { continue };
        let on = q.on.get(bi).copied().unwrap_or(0) != 0;
        let kind = usize::from(q.kind.get(bi).copied().unwrap_or(0));
        let ty = block.types.get(kind);
        let open = st.focus == b;
        let color = rgb_hex(&block.color).unwrap_or(l.lamp);
        let last = q.order.len() - 1;
        let n = counts.get(bi).copied().unwrap_or(1);
        let mv = |key: String, label: &'static str, to: Option<usize>| {
            let order = q.order.clone();
            btn(l, key, label, move |s: &mut State| {
                if let Some(to) = to {
                    let mut o = order.clone();
                    o.swap(i, to);
                    edit(s, |e| e.send(Cmd::Reorder(o)));
                }
            })
        };
        let mut r = row()
            .gap(8.0)
            .center_y()
            .child(dot(color))
            .child(
                row()
                    .key(format!("block-{b}"))
                    .role("button")
                    .label(block.label.clone())
                    .focusable(true)
                    .w(80.0)
                    .on_press(move |s: &mut State| edit(s, |e| e.send(Cmd::Focus(b))))
                    .child(text(block.label.clone()).font(TextStyle::new(14.0, 600.0)).color(l.fg)),
            )
            .child(
                row()
                    .key(format!("on-{b}"))
                    .role("button")
                    .label(format!("{} {}", block.label, if on { "on" } else { "off" }))
                    .focusable(true)
                    .h(26.0)
                    .px(10.0)
                    .radius(13.0)
                    .center_y()
                    .fill(if on { l.on_lamp } else { l.panel })
                    .border(1.0, if on { l.on_lamp } else { l.line })
                    .on_press(move |s: &mut State| edit(s, |e| e.send(Cmd::On(b, !on))))
                    .child(text(if on { "on" } else { "off" }).font(type_::LABEL).color(if on {
                        l.ink
                    } else {
                        l.soft
                    })),
            )
            .child(btn(l, format!("prev-{b}"), "◀", move |s: &mut State| {
                edit(s, |e| e.send(Cmd::Type(b, ((kind + n - 1) % n) as u8)))
            }))
            .child(
                text(ty.map_or_else(|| "?".to_string(), |t| t.name.clone()))
                    .key(format!("type-{b}"))
                    .font(BODY)
                    .color(l.fg)
                    .w(150.0),
            )
            .child(btn(l, format!("next-{b}"), "▶", move |s: &mut State| {
                edit(s, |e| e.send(Cmd::Type(b, ((kind + 1) % n) as u8)))
            }));
        r = r.child(el().grow(1.0));
        r = r.child(mv(format!("up-{b}"), "↑", i.checked_sub(1)));
        r = r.child(mv(format!("down-{b}"), "↓", (i < last).then_some(i + 1)));
        let mut card = col().gap(10.0).child(r);
        if open && let Some(t) = ty {
            let mut ps = col().gap(8.0).px(18.0);
            for (k, p) in t.params.iter().enumerate() {
                let val = q.p.get(bi).and_then(|r| r.get(k)).copied().unwrap_or(0);
                let shown = p
                    .texts
                    .as_ref()
                    .and_then(|t| t.get(usize::from(val.min(100))))
                    .cloned()
                    .unwrap_or_else(|| val.to_string());
                ps = ps.child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(text(p.name.clone()).font(type_::LABEL).color(l.soft).w(80.0))
                        .child(slider(l, b, k as u8, val))
                        .child(
                            text(shown)
                                .key(format!("value-{b}-{k}"))
                                .font(type_::MONO_CAPTION)
                                .color(l.fg),
                        ),
                );
            }
            card = card.child(ps);
        }
        c = c.child(
            card.key(format!("chain-{i}"))
                .padding(10.0)
                .radius(10.0)
                .fill(l.panel)
                .border(1.0, if open { l.lamp } else { l.line }),
        );
    }
    c
}

fn rgb_hex(s: &str) -> Option<Color> {
    rune::color::hex(s)
}

fn presets(l: &Look, e: &Edit, v: &View) -> El {
    let mut c = col().gap(6.0);
    if let Some(n) = e.leaving {
        c = c.child(
            col()
                .key("leave")
                .gap(8.0)
                .padding(12.0)
                .radius(10.0)
                .border(1.0, l.warn)
                .child(
                    text("This sound has changes that are not saved. Playing another sound drops them.")
                        .font(BODY)
                        .color(l.fg)
                        .wrap(),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(primary(l, "leave-yes", "play it anyway", move |s: &mut State| {
                            edit(s, |e| {
                                e.leaving = None;
                                e.send(Cmd::Select(n));
                            })
                        }))
                        .child(btn(l, "leave-no", "keep editing", |s: &mut State| {
                            edit(s, |e| e.leaving = None)
                        })),
                ),
        );
    }
    c = c.child(
        row()
            .gap(8.0)
            .center_y()
            .child(
                el().key("path-field")
                    .w(300.0)
                    .px(10.0)
                    .py(5.0)
                    .radius(7.0)
                    .border(1.0, l.line)
                    .child(
                        text_input(&e.path, BODY)
                            .on_edit(|s: &mut State| &mut s.edit.as_mut().expect("editor open").path)
                            .on_submit(|s: &mut State, _| edit(s, Edit::open_path)),
                    ),
            )
            .child(btn(l, "open-file", "open a preset file", |s: &mut State| {
                edit(s, Edit::open_path)
            })),
    );
    c = c.child(small(
        l,
        "Type the path of a preset .json file, or drop it on the window. It plays on the pedal; save it to keep it.",
    ));
    for sl in &v.slots {
        let n = sl.slot as u8;
        let now = v.state.slot == n;
        let mut r = row()
            .key(format!("slot-{n}"))
            .gap(8.0)
            .center_y()
            .h(36.0)
            .child(
                text(format!("{:02}", sl.slot + 1))
                    .font(type_::MONO_CAPTION)
                    .color(if now { l.lamp } else { l.soft })
                    .w(24.0),
            )
            .child(text(sl.name.clone()).font(BODY).color(l.fg).w(150.0))
            .child(small(l, if sl.saved { "yours" } else { "factory" }).w(60.0))
            .child(el().grow(1.0))
            .child(btn(l, format!("play-{n}"), "play", move |s: &mut State| {
                edit(s, |e| e.play(n))
            }));
        if sl.saved {
            r = r.child(btn(l, format!("factory-{n}"), "factory", move |s: &mut State| {
                edit(s, |e| e.ask(Write::Factory(n)))
            }));
        }
        c = c.child(r.child(btn(l, format!("save-{n}"), "save here", move |s: &mut State| {
            edit(s, |e| e.ask(Write::Save(n)))
        })));
    }
    c
}

impl Edit {
    fn open_path(&mut self) {
        let p = self.path.text.trim().to_string();
        if !p.is_empty() {
            self.notice = None;
            self.send(Cmd::Import(PathBuf::from(p), None));
        }
    }
}

fn models(l: &Look, e: &Edit, v: &View) -> El {
    let mut c = col().gap(8.0);
    c = c.child(
        row()
            .gap(8.0)
            .center_y()
            .child(
                el().key("model-path")
                    .w(300.0)
                    .px(10.0)
                    .py(5.0)
                    .radius(7.0)
                    .border(1.0, l.line)
                    .child(
                        text_input(&e.path, BODY)
                            .on_edit(|s: &mut State| &mut s.edit.as_mut().expect("editor open").path)
                            .on_submit(|s: &mut State, _| edit(s, Edit::open_path)),
                    ),
            )
            .child(btn(l, "add-file", "add a file", |s: &mut State| {
                edit(s, Edit::open_path)
            })),
    );
    c = c.child(small(
        l,
        "Add a .nam model or a .wav cabinet response: type its path, or drop it on the window. It goes into the first free slot, after you say yes.",
    ));
    c = c.child(text("Models").font(TextStyle::new(16.0, 650.0)).color(l.fg));
    match &v.nam {
        None => c = c.child(small(l, "This firmware has no models to add.")),
        Some(list) => {
            for m in list.models.iter().filter(|m| m.user) {
                let n = m.slot.max(0) as u8;
                let mut r = row()
                    .key(format!("nam-{n}"))
                    .gap(8.0)
                    .center_y()
                    .h(34.0)
                    .child(
                        text(format!("{:02}", n + 1))
                            .font(type_::MONO_CAPTION)
                            .color(l.soft)
                            .w(24.0),
                    )
                    .child(
                        text(if m.used { m.name.clone() } else { "empty".into() })
                            .font(BODY)
                            .color(if m.used { l.fg } else { l.soft }),
                    )
                    .child(el().grow(1.0));
                if m.used {
                    r = r.child(btn(l, format!("nam-erase-{n}"), "erase", move |s: &mut State| {
                        edit(s, |e| e.ask(Write::NamErase(n)))
                    }));
                }
                c = c.child(r);
            }
            c = c.child(small(l, format!("{} factory models come with the pedal.", list.nfact)));
        }
    }
    c = c.child(text("Cabinets").font(TextStyle::new(16.0, 650.0)).color(l.fg));
    match &v.ir {
        None => c = c.child(small(l, "This firmware has no cabinets to add.")),
        Some(list) => {
            for m in list.iter().filter(|m| !m.factory) {
                let n = m.slot as u8;
                let mut r = row()
                    .key(format!("ir-{n}"))
                    .gap(8.0)
                    .center_y()
                    .h(34.0)
                    .child(
                        text(format!("{:02}", n + 1))
                            .font(type_::MONO_CAPTION)
                            .color(l.soft)
                            .w(24.0),
                    )
                    .child(
                        text(if m.used { m.name.clone() } else { "empty".into() })
                            .font(BODY)
                            .color(if m.used { l.fg } else { l.soft }),
                    )
                    .child(el().grow(1.0));
                if m.used {
                    r = r.child(btn(l, format!("ir-erase-{n}"), "erase", move |s: &mut State| {
                        edit(s, |e| e.ask(Write::IrErase(n)))
                    }));
                }
                c = c.child(r);
            }
        }
    }
    c
}

fn midi(l: &Look, v: &View) -> El {
    let mut c = col().gap(8.0);
    c = c.child(small(
        l,
        "The pedal answers these MIDI Control Change numbers on its USB MIDI port, on the channel its MIDI page is set to. Values 0 to 127 spread over a setting's 0 to 100.",
    ));
    let line = |what: String, cc: String| {
        row()
            .gap(10.0)
            .h(26.0)
            .center_y()
            .child(text(what).font(BODY).color(l.fg).w(220.0))
            .child(text(cc).font(type_::MONO_CAPTION).color(l.soft))
    };
    c = c.child(line("master volume".into(), midimap::CC_MASTER.to_string()));
    for (b, block) in v.cat.blocks.iter().enumerate().take(usize::from(midimap::NBLK)) {
        let b = b as u8;
        let params = block
            .types
            .iter()
            .map(|t| t.params.len())
            .max()
            .unwrap_or(0)
            .min(usize::from(midimap::NPAR));
        let settings = (0..params as u8)
            .map(|k| midimap::cc_param(b, k).to_string())
            .collect::<Vec<_>>()
            .join(" ");
        c = c.child(
            col()
                .key(format!("midi-{b}"))
                .gap(2.0)
                .padding(8.0)
                .radius(8.0)
                .border(1.0, l.line)
                .child(text(block.name.clone()).font(TextStyle::new(14.0, 600.0)).color(l.fg))
                .child(line(
                    "on, switch, type".into(),
                    format!(
                        "{}, {}, {}",
                        midimap::cc_on(b),
                        midimap::cc_toggle(b),
                        midimap::cc_type(b)
                    ),
                ))
                .child(line("settings".into(), settings)),
        );
    }
    c
}

/// The editor in place of the guide's card.
pub fn view(l: &Look, e: &Edit) -> El {
    let back = btn(l, "edit-back", "‹ back to the guide", |s: &mut State| {
        s.close_editor()
    });
    let pedal_words = e.view.as_ref().map_or_else(String::new, |v| {
        format!("{} · {} kHz", v.info.identity, f64::from(v.info.rate) / 1000.0)
    });
    let head = row()
        .gap(12.0)
        .center_y()
        .child(back)
        .child(
            text("edit my sound")
                .font(TextStyle::new(20.0, 650.0))
                .color(l.fg)
                .role("heading"),
        )
        .child(el().grow(1.0))
        .child(text(pedal_words).font(type_::MONO_CAPTION).color(l.soft));
    let mut root = col()
        .key("editor")
        .w_full()
        .h_full()
        .fill(l.bg)
        .padding(16.0)
        .gap(12.0)
        .child(head);
    match (&e.stage, &e.view) {
        (Stage::Opening(p), _) => {
            root = root.child(
                col()
                    .gap(8.0)
                    .child(text("reading your pedal…").font(BODY).color(l.soft))
                    .child(
                        el().key("track").w(crate::WIDTH).h(4.0).radius(2.0).fill(l.line).child(
                            el().w(crate::WIDTH * (*p as f32).clamp(0.0, 1.0))
                                .h(4.0)
                                .radius(2.0)
                                .fill(l.lamp),
                        ),
                    ),
            );
        }
        (Stage::Gone(why), _) => {
            root = root.child(text(why.clone()).key("gone").font(BODY).color(l.warn).wrap());
        }
        (Stage::Ready, Some(v)) => {
            let mut tabs = row().gap(6.0);
            for (t, key, label) in TABS {
                let on = e.tab == t;
                tabs = tabs.child(
                    row()
                        .key(format!("tab-{key}"))
                        .role("tab")
                        .label(label.to_string())
                        .focusable(true)
                        .h(30.0)
                        .px(14.0)
                        .radius(15.0)
                        .center_y()
                        .fill(if on { l.on_lamp } else { l.panel })
                        .border(1.0, if on { l.on_lamp } else { l.line })
                        .on_press(move |s: &mut State| edit(s, |e| e.tab = t))
                        .child(text(label.to_string()).font(TextStyle::new(13.0, 600.0)).color(if on {
                            l.ink
                        } else {
                            l.fg
                        })),
                );
            }
            root = root.child(tabs);
            let body = match e.tab {
                Tab::Sound => sound(l, e, v),
                Tab::Presets => presets(l, e, v),
                Tab::Models => models(l, e, v),
                Tab::Midi => midi(l, v),
            };
            root = root.child(
                col()
                    .key("tab-body")
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(body.padding(2.0)),
            );
        }
        (Stage::Ready, None) => {}
    }
    if let Some((w, q)) = &e.asking {
        let w = *w;
        root = root.child(
            col()
                .key("asking")
                .gap(8.0)
                .padding(12.0)
                .radius(10.0)
                .fill(l.panel)
                .border(1.0, l.warn)
                .child(text(q.clone()).font(BODY).color(l.fg).wrap())
                .child(
                    text("It stays on the pedal after it is switched off. Write it?")
                        .font(type_::LABEL)
                        .color(l.soft),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(primary(l, "ask-yes", "yes, write it", move |s: &mut State| {
                            edit(s, |e| {
                                e.asking = None;
                                e.send(Cmd::Yes(w));
                            })
                        }))
                        .child(btn(l, "ask-no", "no", |s: &mut State| {
                            edit(s, |e| {
                                e.asking = None;
                                e.send(Cmd::Cancel);
                            })
                        })),
                ),
        );
    }
    if let Some((what, p)) = &e.working {
        root = root.child(
            col()
                .key("working")
                .gap(6.0)
                .child(
                    text(format!("{what}. Do not unplug your pedal."))
                        .font(type_::LABEL)
                        .color(l.warn),
                )
                .child(
                    el().w(crate::WIDTH).h(4.0).radius(2.0).fill(l.line).child(
                        el().w(crate::WIDTH * (*p as f32).clamp(0.0, 1.0))
                            .h(4.0)
                            .radius(2.0)
                            .fill(l.lamp),
                    ),
                ),
        );
    }
    if let Some(n) = &e.notice {
        root = root.child(text(n.clone()).key("notice").font(BODY).color(l.fg).wrap());
    }
    root
}
