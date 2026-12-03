// SPDX-License-Identifier: GPL-3.0-only
//! What the connected pedal is, for the window's status bar: `undertone pedal --json` (a read-only look over USB MIDI, no
//! password) answers one line, and this file reads it. The program does the looking, so the app never reaches the pedal.
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Pedal {
    /// The first look has not answered yet.
    #[default]
    Looking,
    Gamut(String),
    Official(String),
    /// An update stopped halfway: the pedal waits in its update loader.
    Loader,
    /// The chip's USB boot state, which a rescue starts from.
    Boot,
    None,
}

impl Pedal {
    /// The status bar's sentence.
    pub fn words(&self) -> String {
        match self {
            Pedal::Looking => "looking for your pedal…".into(),
            Pedal::Gamut(f) => format!("your pedal runs {f}"),
            Pedal::Official(f) => format!("your pedal runs {f}"),
            Pedal::Loader => "your pedal is waiting for an update to finish".into(),
            Pedal::Boot => "your pedal is in its USB boot state".into(),
            Pedal::None => "no pedal found".into(),
        }
    }
}

/// The program's one line, or None when it is not what `undertone pedal --json` says.
pub fn parse(line: &str) -> Option<Pedal> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let firmware = v["firmware"].as_str().unwrap_or_default().to_string();
    Some(match v["mode"].as_str()? {
        "gamut" => Pedal::Gamut(firmware),
        "official" => Pedal::Official(firmware),
        "loader" => Pedal::Loader,
        "boot" => Pedal::Boot,
        "none" => Pedal::None,
        _ => return None,
    })
}

/// Asks the program; a program that cannot be run or answers otherwise is "no pedal found".
pub fn read(exe: &Path) -> Pedal {
    Command::new(exe)
        .args(["pedal", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|o| parse(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(Pedal::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_lines_are_read_as_each_mode() {
        let line = |mode: &str| format!(r#"{{"mode":"{mode}","firmware":"Gamut 1.0b1"}}"#);
        assert_eq!(parse(&line("gamut")), Some(Pedal::Gamut("Gamut 1.0b1".into())));
        assert_eq!(parse(&line("official")), Some(Pedal::Official("Gamut 1.0b1".into())));
        assert_eq!(parse(&line("loader")), Some(Pedal::Loader));
        assert_eq!(parse(&line("boot")), Some(Pedal::Boot));
        assert_eq!(parse(&line("none")), Some(Pedal::None));
        assert_eq!(parse(&line("sleeping")), None);
        assert_eq!(parse("pedal: Gamut 1.0b1"), None);
    }
}
