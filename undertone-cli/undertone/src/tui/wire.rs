// SPDX-License-Identifier: GPL-3.0-only
//! What `undertone --serve` and the Undertone app say to each other, one JSON object a line over a local connection.
//! The program sends `hello`, then `ask` (a screen that waits for an answer), `show` (a screen that only updates) and
//! at the end `end`; the app sends `answer` (a choice's key, or `back` or `quit`). Each `ask` and each run of a tool
//! has a number, and an answer counts only with the number of the screen it answers, so that a click on a screen that
//! has gone (a double click on "yes, replace it") never answers the next one. This file is built into both programs, so
//! that each side reads what the other writes through the same code.
#![allow(dead_code)] // the program uses the half it sends, the app, which builds this file too, the half it reads

use serde_json::{Value, json};

use super::look::{Foot, Screen, Status};

/// Bumped when a message changes shape; the app refuses a helper that says another number.
pub const PROTOCOL: u64 = 1;

/// The program's messages to the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Say {
    Hello { token: String, kit: String },
    Ask(u64, Screen),
    Show(u64, Screen),
    End(End),
}

/// How the guided screens ended.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct End {
    pub code: i32,
    pub lines: Vec<String>,
    pub backup: Option<String>,
    /// The task to start again as an administrator: the app asks for the password, then starts the program with it.
    pub restart: Option<String>,
    pub stopped: bool,
}

pub fn screen_to_json(s: &Screen) -> Value {
    let status = s.status.as_ref().map(|st| match st {
        Status::Spin(t) => json!({"kind": "spin", "text": t}),
        Status::Ok(t) => json!({"kind": "ok", "text": t}),
        Status::Bar(t, f) => json!({"kind": "bar", "text": t, "fraction": f}),
    });
    let foot = match s.foot {
        Foot::Choose => "choose",
        Foot::Wait => "wait",
        Foot::Busy => "busy",
    };
    json!({
        "title": s.title,
        "lines": s.lines,
        "choices": s.choices.iter().map(|(k, l)| json!({"key": k, "label": l})).collect::<Vec<_>>(),
        "selected": s.selected,
        "pedal": s.pedal,
        "status": status,
        "warn": s.warn,
        "problem": s.problem,
        "finished": s.finished,
        "aside": s.aside,
        "foot": foot,
    })
}

fn text(v: &Value, name: &str) -> Result<String, String> {
    v[name]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("`{name}` is not a string"))
}

fn texts(v: &Value, name: &str) -> Result<Vec<String>, String> {
    v[name]
        .as_array()
        .ok_or_else(|| format!("`{name}` is not a list"))?
        .iter()
        .map(|s| {
            s.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("`{name}` holds a non-string"))
        })
        .collect()
}

pub fn screen_from_json(v: &Value) -> Result<Screen, String> {
    let status = match &v["status"] {
        Value::Null => None,
        s => {
            let t = text(s, "text")?;
            Some(match s["kind"].as_str() {
                Some("spin") => Status::Spin(t),
                Some("ok") => Status::Ok(t),
                Some("bar") => Status::Bar(t, s["fraction"].as_f64().ok_or("`fraction` is not a number")?),
                _ => return Err("`status` has an unknown kind".into()),
            })
        }
    };
    let choices = v["choices"]
        .as_array()
        .ok_or("`choices` is not a list")?
        .iter()
        .map(|c| Ok((text(c, "key")?, text(c, "label")?)))
        .collect::<Result<Vec<_>, String>>()?;
    let flag = |name: &str| {
        v[name]
            .as_bool()
            .ok_or_else(|| format!("`{name}` is not true or false"))
    };
    Ok(Screen {
        title: text(v, "title")?,
        lines: texts(v, "lines")?,
        choices,
        selected: v["selected"].as_u64().ok_or("`selected` is not a number")? as usize,
        pedal: flag("pedal")?,
        status,
        warn: texts(v, "warn")?,
        problem: flag("problem")?,
        finished: flag("finished")?,
        aside: texts(v, "aside")?,
        foot: match v["foot"].as_str() {
            Some("choose") => Foot::Choose,
            Some("wait") => Foot::Wait,
            Some("busy") => Foot::Busy,
            _ => return Err("`foot` is unknown".into()),
        },
    })
}

impl Say {
    pub fn to_line(&self) -> String {
        let v = match self {
            Say::Hello { token, kit } => json!({"hello": {"token": token, "kit": kit, "protocol": PROTOCOL}}),
            Say::Ask(seq, s) => json!({"ask": screen_to_json(s), "seq": seq}),
            Say::Show(seq, s) => json!({"show": screen_to_json(s), "seq": seq}),
            Say::End(e) => json!({"end": {
                "code": e.code, "lines": e.lines, "backup": e.backup, "restart": e.restart, "stopped": e.stopped,
            }}),
        };
        v.to_string()
    }

    pub fn from_line(line: &str) -> Result<Say, String> {
        let v: Value = serde_json::from_str(line).map_err(|e| format!("not JSON: {e}"))?;
        if let Some(h) = v.get("hello") {
            if h["protocol"].as_u64() != Some(PROTOCOL) {
                return Err(format!(
                    "the helper speaks protocol {}, this app {PROTOCOL}",
                    h["protocol"]
                ));
            }
            return Ok(Say::Hello {
                token: text(h, "token")?,
                kit: text(h, "kit")?,
            });
        }
        let seq = v["seq"].as_u64();
        if let Some(s) = v.get("ask") {
            return screen_from_json(s).map(|s| Say::Ask(seq.unwrap_or_default(), s));
        }
        if let Some(s) = v.get("show") {
            return screen_from_json(s).map(|s| Say::Show(seq.unwrap_or_default(), s));
        }
        if let Some(e) = v.get("end") {
            return Ok(Say::End(End {
                code: e["code"].as_i64().ok_or("`code` is not a number")? as i32,
                lines: texts(e, "lines")?,
                backup: e["backup"].as_str().map(str::to_string),
                restart: e["restart"].as_str().map(str::to_string),
                stopped: e["stopped"].as_bool().ok_or("`stopped` is not true or false")?,
            }));
        }
        Err("an unknown message".into())
    }
}

/// The app's answer to the screen numbered `seq`: a choice's key, or `back` or `quit`.
pub fn answer_line(seq: u64, key: &str) -> String {
    json!({"answer": key, "seq": seq}).to_string()
}

pub fn answer_from_line(line: &str) -> Option<(u64, String)> {
    let v: Value = serde_json::from_str(line).ok()?;
    Some((v["seq"].as_u64()?, v["answer"].as_str()?.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen as the guided write step shows it, with every field a screen can carry.
    fn busy() -> Screen {
        let mut s = Screen::new("fixing your pedal", &["Leave the cable alone."]).pedal();
        s.status = Some(Status::Bar("updating your pedal".into(), 0.42));
        s.warn = vec!["do not unplug: your pedal is being updated".into()];
        s.aside = vec!["copy of your pedal: /Users/ana/OpenPocket-rescue/blackbox-20261202-101500.dump.bin".into()];
        s.foot = Foot::Busy;
        s.selected = 1;
        s.problem = true;
        s.finished = true;
        s
    }

    #[test]
    fn a_screen_is_read_back_as_it_was_written() {
        for screen in [
            busy(),
            Screen::new("replace the software?", &["A copy is saved first."])
                .choices(&[("no", "no, stop here"), ("yes", "yes, replace it")]),
        ] {
            let line = Say::Ask(7, screen.clone()).to_line();
            assert!(!line.contains('\n'), "one message is one line");
            assert_eq!(Say::from_line(&line), Ok(Say::Ask(7, screen)));
        }
    }

    #[test]
    fn the_end_is_read_back_with_its_restart_and_backup() {
        let end = End {
            code: 0,
            lines: vec!["Done.".into()],
            backup: Some("/Users/ana/OpenPocket-rescue/blackbox-20261202-101500.dump.bin".into()),
            restart: Some("rescue".into()),
            stopped: false,
        };
        assert_eq!(Say::from_line(&Say::End(end.clone()).to_line()), Ok(Say::End(end)));
    }

    #[test]
    fn a_hello_of_another_protocol_is_refused() {
        let line = r#"{"hello":{"token":"ab","kit":"3","protocol":2}}"#;
        assert!(Say::from_line(line).unwrap_err().contains("protocol 2"));
    }

    #[test]
    fn an_answer_is_its_key() {
        assert_eq!(answer_from_line(&answer_line(4, "yes")), Some((4, "yes".into())));
        assert_eq!(answer_from_line("{\"answer\": 3, \"seq\": 1}"), None);
        assert_eq!(answer_from_line("{\"answer\": \"yes\"}"), None);
    }
}
