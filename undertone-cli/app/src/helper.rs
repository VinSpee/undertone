// SPDX-License-Identifier: GPL-3.0-only
//! Starting `undertone --serve`: as the person for the menu, and for a task through the system's own dialog for the
//! right to run it as an administrator: macOS `osascript` ("administrator privileges"), Linux `pkexec`, Windows UAC
//! (PowerShell's `Start-Process -Verb RunAs`). On macOS and Linux the helper gets SUDO_USER, SUDO_UID and SUDO_GID, so
//! that the backups it makes are handed back to the person, as they are when the terminal program runs under sudo; on
//! Windows, where the administrator may be another account, it is told the person's backup folder.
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
/// app, and starting it would start the app again, without end. That is why the Windows and Linux folders name it
/// `undertone-helper`.
fn near(me: &Path) -> Option<PathBuf> {
    let folder = me.parent()?;
    let me = me.canonicalize().ok()?;
    let helper = format!("undertone-helper{}", std::env::consts::EXE_SUFFIX);
    [
        folder.join("../Resources/undertone"),
        folder.join("undertone"),
        folder.join(helper),
    ]
    .into_iter()
    .find(|p| p.is_file() && p.canonicalize().is_ok_and(|p| p != me))
}

/// What the app says instead of starting anything: a program it could not find. The window shows it as it shows any
/// helper that could not start, with a way to close.
pub struct Missing(pub String);

impl Launcher for Missing {
    fn launch(&self, _: &Start, _: &str, _: &str) -> std::io::Result<Box<dyn Helper>> {
        Err(std::io::Error::other(self.0.clone()))
    }
}

impl Undertone {
    pub fn new(exe: PathBuf) -> Undertone {
        Undertone { exe }
    }
}

/// How the system asks for the right to run the program as an administrator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dialog {
    /// macOS: `do shell script ... with administrator privileges`.
    Osascript,
    /// Linux: polkit's `pkexec`, which needs an authentication agent in the person's session.
    Pkexec,
    /// Windows: User Account Control.
    Uac,
}

pub const DIALOG: Dialog = if cfg!(windows) {
    Dialog::Uac
} else if cfg!(target_os = "macos") {
    Dialog::Osascript
} else {
    Dialog::Pkexec
};

/// What the helper is told about the person who asked, which the administrator account may not be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    /// SUDO_USER, SUDO_UID and SUDO_GID, as `sudo` sets them.
    pub sudo: Vec<(&'static str, String)>,
    /// The folder for the backups, when the helper's own home would be somebody else's.
    pub backups: Option<String>,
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

/// One argument of a Windows command line: in double quotes when it has a space.
fn windows_arg(arg: &str) -> String {
    if arg.contains(' ') {
        format!("\"{arg}\"")
    } else {
        arg.to_string()
    }
}

/// The PowerShell that starts `exe` with `args` through UAC and waits for it, and ends with its exit code; 1223, Windows'
/// ERROR_CANCELLED, when the person closed the dialog.
pub fn uac_script(exe: &str, args: &[String]) -> String {
    let literal = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let list = args.iter().map(|a| windows_arg(a)).collect::<Vec<_>>().join(" ");
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         try {{\n\
         \x20 $p = Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -WindowStyle Hidden -Wait -PassThru\n\
         \x20 exit $p.ExitCode\n\
         }} catch {{\n\
         \x20 $e = $_.Exception\n\
         \x20 while ($e.InnerException) {{ $e = $e.InnerException }}\n\
         \x20 if ($e -is [System.ComponentModel.Win32Exception] -and $e.NativeErrorCode -eq 1223) {{ exit 1223 }}\n\
         \x20 [Console]::Error.WriteLine($_.Exception.Message)\n\
         \x20 exit 1\n\
         }}\n",
        literal(exe),
        literal(&list)
    )
}

/// PowerShell's `-EncodedCommand`: the script as UTF-16, in base64, so that no quoting of a command line can change it.
pub fn encoded(script: &str) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                ABC[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// The program and arguments that run `exe` with `args` as an administrator, after the system's dialog.
pub fn elevation(dialog: Dialog, exe: &Path, args: &[String], person: &Person) -> (String, Vec<String>) {
    let exe = exe.display().to_string();
    let as_sudo = || -> Vec<String> {
        let mut words = vec![];
        words.extend(person.sudo.iter().map(|(name, value)| format!("{name}={value}")));
        words.push(exe.clone());
        words.extend(args.iter().cloned());
        words
    };
    match dialog {
        Dialog::Osascript => {
            let mut words = vec!["env".to_string()];
            words.extend(as_sudo());
            ("osascript".into(), vec!["-e".into(), admin_script(&words)])
        }
        Dialog::Pkexec => {
            let mut words = vec!["/usr/bin/env".to_string()];
            words.extend(as_sudo());
            ("/usr/bin/pkexec".into(), words)
        }
        Dialog::Uac => {
            let mut args = args.to_vec();
            if let Some(folder) = &person.backups {
                args.extend(["--backups".into(), folder.clone()]);
            }
            let shell = std::env::var("SystemRoot")
                .map(|root| format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"))
                .unwrap_or_else(|_| "powershell.exe".into());
            (
                shell,
                ["-NoProfile", "-NonInteractive", "-EncodedCommand"]
                    .map(String::from)
                    .into_iter()
                    .chain([encoded(&uac_script(&exe, &args))])
                    .collect(),
            )
        }
    }
}

/// Did the person close the dialog, from how the command that raised it ended?
fn cancelled(dialog: Dialog, code: Option<i32>, stderr: &str) -> bool {
    match dialog {
        // "User canceled. (-128)"
        Dialog::Osascript => stderr.contains("-128"),
        // 126: the authentication dialog was dismissed; 127 is any other failure, such as no agent to ask
        Dialog::Pkexec => code == Some(126),
        Dialog::Uac => code == Some(1223),
    }
}

#[cfg(unix)]
fn id(flag: &str) -> Option<String> {
    let out = Command::new("id").arg(flag).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(windows)]
fn person() -> Person {
    let backups = std::env::var_os("USERPROFILE").map(|home| Path::new(&home).join("OpenPocket-rescue"));
    Person {
        sudo: vec![],
        backups: backups.map(|p| p.display().to_string()),
    }
}

#[cfg(unix)]
fn person() -> Person {
    let mut sudo = vec![];
    for (name, flag) in [("SUDO_USER", "-un"), ("SUDO_UID", "-u"), ("SUDO_GID", "-g")] {
        if let Some(v) = id(flag) {
            sudo.push((name, v));
        }
    }
    Person { sudo, backups: None }
}

/// Why a program that is run as root must not be run: another user could have changed it.
#[cfg(unix)]
fn untrusted(mode: u32, owner: u32, me: u32) -> Option<&'static str> {
    if mode & 0o022 != 0 {
        Some("can be changed by other users")
    } else if owner != me && owner != 0 {
        Some("belongs to another user")
    } else {
        None
    }
}

/// The program is run as an administrator, so it must not be one that another user could have changed. (On Windows the
/// UAC dialog names the file it starts, and its folder is the person's own.)
fn trusted(exe: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(exe).map_err(|e| format!("cannot read {}: {e}", exe.display()))?;
        let me = id("-u").and_then(|u| u.parse().ok()).unwrap_or(u32::MAX);
        if let Some(why) = untrusted(meta.mode(), meta.uid(), me) {
            return Err(format!("{} {why}; it is not run as an administrator", exe.display()));
        }
    }
    #[cfg(not(unix))]
    let _ = exe;
    Ok(())
}

/// A helper's window is never shown: on Windows it is a console program.
fn quiet(command: &mut Command) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(not(windows))]
    let _ = command;
}

pub struct Process {
    child: Option<Child>,
    /// The dialog that was raised, if the program was started as an administrator.
    asked: Option<Dialog>,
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
        if self.asked.is_some_and(|d| cancelled(d, status.code(), &why)) {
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
        let mut args: Vec<String> = ["--serve", addr, "--token", token].map(String::from).to_vec();
        let (mut command, asked) = match start {
            Start::Menu => (Command::new(&self.exe), None),
            Start::Admin(task) => {
                args.extend(["--start".into(), task.clone()]);
                // UNDERTONE_APP_UNPRIVILEGED runs the helper as the person, with no dialog: for the simulated pedal,
                // which needs no right. It can only lower what the helper may do.
                if std::env::var_os("UNDERTONE_APP_UNPRIVILEGED").is_some() {
                    (Command::new(&self.exe), None)
                } else {
                    trusted(&self.exe).map_err(std::io::Error::other)?;
                    let (program, words) = elevation(DIALOG, &self.exe, &args, &person());
                    args = words;
                    (Command::new(program), Some(DIALOG))
                }
            }
        };
        quiet(&mut command);
        let child = command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match asked {
                Some(Dialog::Pkexec) => std::io::Error::new(
                    e.kind(),
                    format!(
                        "pkexec, which asks for the password on Linux, could not start ({e}): is polkit installed?"
                    ),
                ),
                _ => e,
            })?;
        Ok(Box::new(Process {
            child: Some(child),
            asked,
        }))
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

    fn args(start: &str) -> Vec<String> {
        ["--serve", "127.0.0.1:5", "--token", "t", "--start", start]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn on_linux_pkexec_runs_env_with_the_persons_ids_and_then_the_helper() {
        let person = Person {
            sudo: vec![
                ("SUDO_USER", "ana".into()),
                ("SUDO_UID", "1000".into()),
                ("SUDO_GID", "1000".into()),
            ],
            backups: None,
        };
        let (program, words) = elevation(
            Dialog::Pkexec,
            Path::new("/opt/Undertone/undertone-helper"),
            &args("check"),
            &person,
        );
        assert_eq!(program, "/usr/bin/pkexec");
        assert_eq!(
            words,
            [
                "/usr/bin/env",
                "SUDO_USER=ana",
                "SUDO_UID=1000",
                "SUDO_GID=1000",
                "/opt/Undertone/undertone-helper",
                "--serve",
                "127.0.0.1:5",
                "--token",
                "t",
                "--start",
                "check",
            ]
        );
    }

    #[test]
    fn on_macos_the_same_words_go_through_one_applescript() {
        let person = Person {
            sudo: vec![("SUDO_USER", "ana".into())],
            backups: None,
        };
        let (program, words) = elevation(
            Dialog::Osascript,
            Path::new("/Applications/Undertone.app/Contents/Resources/undertone"),
            &args("rescue"),
            &person,
        );
        assert_eq!(program, "osascript");
        assert_eq!(
            words,
            [
                "-e",
                "do shell script \"'env' 'SUDO_USER=ana' '/Applications/Undertone.app/Contents/Resources/undertone' '--serve' '127.0.0.1:5' '--token' 't' '--start' 'rescue'\" with administrator privileges",
            ]
        );
    }

    #[test]
    fn on_windows_uac_starts_the_helper_hidden_with_the_persons_backup_folder() {
        let exe = r"C:\Users\O'Neil\Undertone\undertone-helper.exe";
        let person = Person {
            sudo: vec![],
            backups: Some(r"C:\Users\Ana Lopez\OpenPocket-rescue".into()),
        };
        let (program, words) = elevation(Dialog::Uac, Path::new(exe), &args("check"), &person);
        assert!(program.ends_with("powershell.exe"), "{program}");
        let script = uac_script(
            exe,
            &[args("check"), vec!["--backups".into(), person.backups.clone().unwrap()]].concat(),
        );
        assert_eq!(
            words,
            ["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded(&script)]
        );
        assert!(
            script.contains(r#"-FilePath 'C:\Users\O''Neil\Undertone\undertone-helper.exe' -ArgumentList '--serve 127.0.0.1:5 --token t --start check --backups "C:\Users\Ana Lopez\OpenPocket-rescue"' -Verb RunAs"#),
            "{script}"
        );
    }

    #[test]
    fn powershell_reads_the_script_as_utf16_in_base64() {
        assert_eq!(encoded("a"), "YQA=");
        assert_eq!(encoded("Hi"), "SABpAA==");
        assert_eq!(encoded("é"), "6QA=");
    }

    #[test]
    fn each_dialog_tells_a_closed_window_from_a_failure() {
        assert!(cancelled(
            Dialog::Osascript,
            Some(1),
            "execution error: User canceled. (-128)"
        ));
        assert!(!cancelled(
            Dialog::Osascript,
            Some(1),
            "execution error: not allowed (-60005)"
        ));
        assert!(cancelled(Dialog::Pkexec, Some(126), ""));
        assert!(!cancelled(
            Dialog::Pkexec,
            Some(127),
            "Error getting authority: no agent"
        ));
        assert!(cancelled(Dialog::Uac, Some(1223), ""));
        assert!(!cancelled(Dialog::Uac, Some(1), "no such file"));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_run_as_root_must_be_the_persons_or_roots_and_written_by_no_one_else() {
        assert_eq!(untrusted(0o100755, 501, 501), None);
        assert_eq!(untrusted(0o100755, 0, 501), None);
        assert_eq!(untrusted(0o100775, 501, 501), Some("can be changed by other users"));
        assert_eq!(untrusted(0o100757, 0, 501), Some("can be changed by other users"));
        assert_eq!(untrusted(0o100755, 502, 501), Some("belongs to another user"));
    }

    /// The runner's account is an administrator with UAC set to ask nothing, so the real script runs unattended.
    #[cfg(windows)]
    #[test]
    fn the_real_uac_script_runs_a_program_and_gives_back_its_exit_code() {
        let run = |exe: &str, args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let (program, words) = elevation(Dialog::Uac, Path::new(exe), &args, &Person::default());
            Command::new(program).args(words).output().unwrap()
        };
        assert_eq!(run("cmd.exe", &["/c", "exit", "7"]).status.code(), Some(7));
        let missing = run(r"C:\no\such\undertone-helper.exe", &[]);
        assert_eq!(missing.status.code(), Some(1));
        assert!(!String::from_utf8_lossy(&missing.stderr).trim().is_empty());
    }
}
