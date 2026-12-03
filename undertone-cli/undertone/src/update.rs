// SPDX-License-Identifier: GPL-3.0-only
//! Updating Gamut with the pedal running, over USB MIDI: the look at the pedal and the package that comes first (the
//! dry run), then the write. The protocol is `undertone_protocol::ota`, a port of docs/pxota.js; this file picks the
//! package for the pedal's model from the site's manifest, checks it before anything is sent, and puts the steps in the
//! lines the guided screens read (`tui/progress.rs`). A write needs the `Go` that only a clear dry run and the person's
//! "yes" make.
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use undertone_protocol::ota::{DryRun, Fail, Go, Identified, Midi, Mode, Options, Step, Timing, Updater};
use undertone_protocol::pkg::{self, ManifestEntry};

/// Where Gamut's packages and manifest are (`manifest.json` and the `.fwsc` files): the Undertone site, or a folder or
/// address in UNDERTONE_SITE (a test build, or the folder `node tools/op.mjs package` made).
pub const SITE: &str = "https://undertone.vinspee.me/firmware/";

pub fn site() -> String {
    std::env::var("UNDERTONE_SITE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SITE.into())
}

/// One file of the site: downloaded with the computer's own curl, or read from the folder.
fn fetch(site: &str, name: &str) -> Result<Vec<u8>, String> {
    if site.starts_with("http://") || site.starts_with("https://") {
        let url = format!("{}/{name}", site.trim_end_matches('/'));
        let out = Command::new("curl")
            .args(["-fsSL", "--max-time", "120", &url])
            .output()
            .map_err(|e| format!("cannot run curl: {e}"))?;
        if !out.status.success() {
            return Err(format!("could not download {url}"));
        }
        return Ok(out.stdout);
    }
    let path = Path::new(site).join(name);
    std::fs::read(&path).map_err(|e| format!("cannot read {}: {}", path.display(), crate::kit::reason(&e)))
}

/// What a look found: the pedal, the checked package for it and what the update would do.
#[derive(Clone)]
pub struct Looked {
    pub dry: DryRun,
    pub image: Vec<u8>,
    pub product: String,
    /// The firmware's product id when it is not Gamut itself.
    pub app: Option<String>,
    pub package: String,
}

fn fail(f: Fail) -> String {
    if f.detail.is_empty() {
        f.message
    } else {
        format!("{} ({})", f.message, f.detail)
    }
}

/// The pedal on the USB MIDI ports and what it runs, nothing sent but the identity and information queries.
pub fn pedal(midi: &mut dyn Midi) -> Option<Identified> {
    Updater::new(midi, Timing::default()).identify(true)
}

/// The words of the pedal's mode for the app's status bar.
pub fn mode_name(m: Option<Mode>) -> &'static str {
    match m {
        Some(Mode::Gamut) => "gamut",
        Some(Mode::Official) => "official",
        Some(Mode::UpdateLoader) => "loader",
        None => "none",
    }
}

/// The dry run: the pedal, then the package for its model, checked against the site's manifest, then the pedal's answer
/// to it. Nothing is written.
pub fn look(midi: &mut dyn Midi, site: &str, say: &mut dyn FnMut(&str)) -> Result<Looked, String> {
    say("waiting for the pedal");
    let Some(found) = pedal(midi) else {
        return Err(
            "no pedal found: plug it in with its USB cable and switch it on. If another program uses USB MIDI, \
                    close it"
                .into(),
        );
    };
    say("pedal found");
    let model = match found.mode() {
        Some(Mode::UpdateLoader) => {
            return Err(
                "an update stopped halfway and the pedal is waiting for it to finish: use the installer page \
                        to finish it"
                    .into(),
            );
        }
        Some(Mode::Official) | Some(Mode::Gamut) => found.id.model.clone(),
        None => return Err(format!("this is not a Pocket X or BlackBox: it says {}", found.id.text)),
    };
    let manifest: Value = serde_json::from_slice(&fetch(site, "manifest.json")?)
        .map_err(|e| format!("the manifest of {site} is not readable: {e}"))?;
    let listed = manifest["packages"]
        .as_array()
        .and_then(|l| l.iter().find(|p| p["model"] == model.as_str()))
        .ok_or_else(|| format!("{site} lists no Gamut package for the {model}"))?;
    let text = |k: &str| listed[k].as_str().map(str::to_string);
    let (Some(file), Some(product), Some(sha), Some(size)) =
        (text("file"), text("product"), text("sha256"), listed["size"].as_u64())
    else {
        return Err("the manifest's package entry is incomplete".into());
    };
    let bytes = fetch(site, &file)?;
    let verified = pkg::verify_package(
        &bytes,
        &ManifestEntry {
            product: &product,
            size: size as usize,
            sha256: &sha,
        },
    )?;
    say(&format!("package checked: {file}"));
    let dry = Updater::new(midi, Timing::default())
        .dry_run(&verified.image, &product, false)
        .map_err(fail)?;
    Ok(Looked {
        dry,
        image: verified.image,
        app: manifest["app"]["id"].as_str().map(str::to_string),
        package: file,
        product,
    })
}

/// The update, in the lines the guided screens read. Returns the pedal's closing line.
pub fn write(midi: &mut dyn Midi, looked: &Looked, go: &Go, say: &mut dyn FnMut(&str)) -> Result<String, String> {
    let total = looked.image.len();
    let opts = Options {
        app: looked.app.as_deref(),
        ..Options::default()
    };
    let mut step = |s: Step| match s {
        Step::Start(t) => say(&format!("pedal found: {t}")),
        Step::Verify { .. } => say("update checking"),
        Step::Loader => say("update loader running"),
        Step::Write { at, .. } => say(&format!("written {at}/{total}")),
        Step::Reboot => say("run-app sent"),
        Step::Done(_) => {}
    };
    Updater::new(midi, Timing::default())
        .install(&looked.image, &looked.product, &mut step, &opts, go)
        .map_err(fail)
}

/// The dry run's findings as sentences for the person: what the pedal runs, what the update is and what stands in the way.
pub fn findings(l: &Looked) -> Vec<String> {
    let mut lines = vec![
        format!("Your pedal runs {}.", l.dry.pedal.firmware()),
        format!("Undertone will put {} on it.", l.package),
    ];
    if !l.dry.model_ok {
        lines.push("That package is for another model: nothing will be sent.".into());
    }
    lines.extend(l.dry.refusal.iter().cloned());
    lines.extend(l.dry.warning.iter().cloned());
    lines.iter().flat_map(|l| wrap(l, WIDTH)).collect()
}

/// A screen's lines are one terminal row each (`tui/look.rs`).
const WIDTH: usize = 58;

pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(last) if last.chars().count() + 1 + word.chars().count() <= width => {
                last.push(' ');
                last.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// What a person's "yes" does here, and nothing else: the answer, checked against the dry run.
pub fn go(l: &Looked, answer: &str) -> Option<Go> {
    Go::new(&l.dry, answer)
}
