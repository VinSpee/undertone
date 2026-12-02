// SPDX-License-Identifier: GPL-3.0-only
//! Starting `undertone --serve`: as the person for the menu, and for a task through the system's password dialog
//! (macOS: `osascript` with administrator privileges). The helper gets SUDO_USER, SUDO_UID and SUDO_GID, so that the
//! backups it makes are handed back to the person, as they are when the terminal program runs under sudo.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::session::{Exit, Helper, Launcher, Start};

pub struct Undertone {
    exe: PathBuf,
}

/// The program next to the app: in a bundle's Resources folder, or beside it. UNDERTONE_HELPER names another.
pub fn find() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("UNDERTONE_HELPER") {
        return Ok(PathBuf::from(path));
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    near(&me).ok_or_else(|| "the undertone program is missing from the app".into())
}

/// A file is not the program when it is the app itself: on a case-insensitive disk `undertone` beside `Undertone` is the
/// app, and starting it would start the app again, without end.
fn near(me: &Path) -> Option<PathBuf> {
    let folder = me.parent()?;
    let me = me.canonicalize().ok()?;
    [folder.join("../Resources/undertone"), folder.join("undertone")]
        .into_iter()
        .find(|p| p.is_file() && p.canonicalize().is_ok_and(|p| p != me))
}

impl Undertone {
    pub fn new(exe: PathBuf) -> Undertone {
        Undertone { exe }
    }
}

/// Single quotes for the shell, one argument.
pub fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

/// The AppleScript that runs `words` as an administrator: its string literal escapes the backslash and the quote.
pub fn admin_script(words: &[String]) -> String {
    let command = words.iter().map(|w| shell_quote(w)).collect::<Vec<_>>().join(" ");
    let literal = command.replace('\\', "\\\\").replace('"', "\\\"");
    format!("do shell script \"{literal}\" with administrator privileges")
}

fn id(flag: &str) -> Option<String> {
    let out = Command::new("id").arg(flag).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The program is run as root, so it must not be one that another user could have changed.
fn trusted(exe: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(exe).map_err(|e| format!("cannot read {}: {e}", exe.display()))?;
    if meta.mode() & 0o022 != 0 {
        return Err(format!(
            "{} can be changed by other users; it is not run as an administrator",
            exe.display()
        ));
    }
    Ok(())
}

pub struct Process {
    child: Option<Child>,
}

impl Helper for Process {
    fn exited(&mut self) -> Option<Exit> {
        let child = self.child.as_mut()?;
        let status = child.try_wait().ok()??;
        let mut why = String::new();
        if let Some(mut err) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut err, &mut why);
        }
        if status.success() {
            return Some(Exit::Failed("the undertone program ended before it started".into()));
        }
        // osascript: "User canceled. (-128)" when the password dialog is closed
        if why.contains("-128") {
            return Some(Exit::Cancelled);
        }
        let why = why.trim();
        Some(Exit::Failed(if why.is_empty() {
            "the undertone program could not start".into()
        } else {
            why.to_string()
        }))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || drop(child.wait()));
        }
    }
}

impl Launcher for Undertone {
    fn launch(&self, start: &Start, addr: &str, token: &str) -> std::io::Result<Box<dyn Helper>> {
        let serve = ["--serve", addr, "--token", token];
        let mut command = match start {
            Start::Menu => {
                let mut c = Command::new(&self.exe);
                c.args(serve);
                c
            }
            Start::Admin(task) => {
                let mut words: Vec<String> = vec![self.exe.display().to_string()];
                words.extend(serve.map(String::from));
                words.extend(["--start".into(), task.clone()]);
                // UNDERTONE_APP_UNPRIVILEGED runs the helper as the person, with no password dialog: for the
                // simulated pedal, which needs no right. It can only lower what the helper may do.
                if std::env::var_os("UNDERTONE_APP_UNPRIVILEGED").is_some() {
                    let mut c = Command::new(&self.exe);
                    c.args(&words[1..]);
                    c
                } else {
                    trusted(&self.exe).map_err(std::io::Error::other)?;
                    let mut env = vec!["env".to_string()];
                    for (name, flag) in [("SUDO_USER", "-un"), ("SUDO_UID", "-u"), ("SUDO_GID", "-g")] {
                        if let Some(v) = id(flag) {
                            env.push(format!("{name}={v}"));
                        }
                    }
                    env.extend(words);
                    let mut c = Command::new("osascript");
                    c.arg("-e").arg(admin_script(&env));
                    c
                }
            }
        };
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(Box::new(Process { child: Some(child) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_is_never_taken_for_its_own_program() {
        let folder = std::env::temp_dir().join(format!("undertone-near-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let me = folder.join("Undertone");
        std::fs::write(&me, b"app").unwrap();
        assert_eq!(near(&me), None);
        std::fs::create_dir_all(folder.join("Resources")).unwrap();
        std::fs::create_dir_all(folder.join("MacOS")).unwrap();
        let (app, program) = (folder.join("MacOS/Undertone"), folder.join("Resources/undertone"));
        std::fs::write(&app, b"app").unwrap();
        std::fs::write(&program, b"program").unwrap();
        assert_eq!(
            near(&app).map(|p| p.canonicalize().unwrap()),
            Some(program.canonicalize().unwrap())
        );
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_path_with_a_quote_and_a_space_stays_one_shell_word() {
        assert_eq!(
            shell_quote("/Users/o'neil/Undertone app/undertone"),
            r"'/Users/o'\''neil/Undertone app/undertone'"
        );
    }

    #[test]
    fn the_script_escapes_what_applescript_reads_inside_its_quotes() {
        let words = ["env", "SUDO_USER=ana", r"/Apps/Un\dertone/undertone", "--token", "a\"b"].map(String::from);
        assert_eq!(
            admin_script(&words),
            r#"do shell script "'env' 'SUDO_USER=ana' '/Apps/Un\\dertone/undertone' '--token' 'a\"b'" with administrator privileges"#
        );
    }
}
