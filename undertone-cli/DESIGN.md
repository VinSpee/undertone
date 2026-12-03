# undertone as one program

`undertone` rescues a BlackBox that will not start, puts Gamut on a BlackBox, or checks what a pedal holds, over its
USB cable. Today it is a Python command (`tools/undertone.py`, its guided screens `tools/undertone_screens.py`, the
launchers `undertone` and `undertone.cmd`), and it needs Python 3 and, on a Mac, Homebrew's libusb. This folder builds
the same command as one Rust program that needs nothing installed. The Python command is the specification and stays
the fallback until the owner has proven the program on a real pedal.

So far the folder holds the workspace, this design, the CI, the protocol library, the program's commands `rescue`,
`install` and `check`, and its guided screens, each tested against the Python command's own runs on simulated pedals.
Each release carries the programs, and the installer's Rescue card offers them beside the kit
([Release](#release)). Nothing in it has run on a real pedal yet.

## Layout

| Path | What it is |
| --- | --- |
| `protocol/` | The library `undertone-protocol`: the pedal's protocols, checks and plans, with no USB code and no `unsafe` |
| `undertone/` | The program: the USB transports, the commands, the guided screens |
| `editor/` | The editor library: a Rust port of the page's editor ([The editor](#the-editor)) |
| `app/` | The Undertone app: the guided screens in a window, drawn with Rune ([The app](#the-app)); a workspace of its own |
| `rust-toolchain.toml` | The pinned Rust release, 1.99.1 |
| `Cargo.lock` | Every dependency at an exact version |

The folder sits at the top of the repository beside `formal/` and `site/`, because it is a project of its own with its
own build, not a script in `tools/`.

## Crates

Few dependencies, each pinned with `=` in `Cargo.toml` and locked in `Cargo.lock`:

- **USB on macOS and Linux: `rusb` with its `vendored` feature.** It builds libusb 1.0.27 from source into the
  program, so it needs no Homebrew and no system library. On Linux it finds devices through netlink and does not load
  libudev. Windows does not use it (see [Windows](#windows)).
- **USB on Windows: `windows-sys`** (stage 3), for `CreateFileW` and `DeviceIoControl` with
  `IOCTL_SCSI_PASS_THROUGH_DIRECT`, as `tools/uboot_rescue.py` calls them through ctypes.
- **Screens: `ratatui` with `crossterm`** (stage 4). crossterm reads keys and sets the terminal mode on macOS, Linux
  and Windows, which the Python screens do by hand with termios and msvcrt.
- **Ctrl-C in the plain view: `ctrlc`**, which sets the handler on macOS, Linux and Windows with no `unsafe` of ours. The
  full-screen view reads Ctrl-C as a key, so it needs none.
- **Arguments: `clap`** with only the derive, help, usage and error-context features. The commands and options are
  those of `tools/undertone.py`.
- **USB MIDI on macOS and Windows: `midir`** (CoreMIDI and WinMM), for the update with the pedal running
  ([Updating over USB MIDI](#updating-over-usb-midi)). Linux has no MIDI here yet: its ALSA library is a system
  dependency, and this program carries none.
- **SHA-256: `sha2`** (stage 2), for the loader pin, the Gamut release pin and the source digest of a confirmation.
  CRC-32 (zlib's) and JieLi's CRC-16 are a few lines each and are written out, as in `tools/pocketx_fw.py`.

There is no async runtime. One worker thread runs a tool while the screen's thread draws and reads keys; they talk
over a channel of log lines and one stop flag, as `undertone_screens.run_in_background` does with a queue and an event.
The loader is downloaded with the computer's own `curl` (macOS, Linux and Windows 10 and later ship it), so the program
carries no TLS code. Its SHA-256 is checked either way, and `--loader FILE` still works offline.

## Protocol and screens

The protocol crate ports `tools/uboot_rescue.py`, the plan of `tools/uboot_install.py`, `tools/pd40_recovery.py`'s
hello and leave, and the checks of `tools/pocketx_fw.py`, `tools/pd40_install.py` (`check_area`) and
`rescue/kit/tools/head_fingerprint.py`. It reaches a device only through two traits:

- `Msc`, the chip's USB boot state as a mass-storage device: `execute(cdb, out, in_len, timeout)`. libusb's bulk-only
  transport implements it on macOS and Linux, SCSI pass-through on Windows, and the simulated pedal in the tests.
- `RecoveryDevice`, M-VAVE's recovery mode: a vendor IN request, one bulk OUT frame, one bulk IN read.

The bus that finds devices, and the clock and sleep the waits use, are passed in the same way, so the tests run every
wait on a fake clock as the Python simulators do.

**The write needs a confirmation.** Every function that can erase or write takes a `Confirmed` value. Its field is
private and it has one constructor, which takes the report of the read-only run and the person's answer, and returns a
value only for "yes" (typed on the command line, or the "yes" choice of the guided "replace the software?" screen). It
carries the SHA-256 of the source that run compared, and the write refuses any other source. A run that writes consumes
it, so a retry after a failed write needs a new answer: the re-confirmation rule is enforced by the type, not by a check
that could be forgotten. The protocol crate has `#![forbid(unsafe_code)]`.

**The screens are a state machine over the protocol.** The guided flow is `undertone_screens.Guide`, state for state:
each state shows one screen and names the next. The screen is drawn from a plain description (title, lines, choices,
status, warning), which a full-screen view renders with ratatui and a plain view prints as numbered questions, as
`AnsiView` and `PlainView` do. The states and the order are the Python screens'. The copy began as theirs and was then
edited for people who have never used a terminal; `tui/tests.rs` lists each edited text beside the Python text it
stands for.

## The Python tools are the specification

The port reads `tools/uboot_rescue.py`, `tools/uboot_install.py`, `tools/pd40_recovery.py`, `tools/undertone.py` and
`tools/undertone_screens.py` line by line, and keeps their commands, frames, messages and exit codes. These rules are
kept, each with a test:

1. **A read-only run first.** A rescue starts with the check, an install with the dry run. Both read the whole flash,
   save a backup, compare, send run-app and write nothing. The write is a second run, after the answer.
2. **A backup before any write.** Every run reads the whole 1 MiB flash and saves it before the plan is even computed:
   `~/OpenPocket-rescue/blackbox-YYYYMMDD-HHMMSS.dump.bin` in the home of the person who typed `sudo`, synced to disk,
   its size checked, and handed back to that person. One backup per run, on its first pass; `--backup-dir` changes the
   folder. The guided screens also write the tools' raw lines to `undertone-<time>.log` beside it.
3. **An explicit answer before any write.** On the command line the question ends in "Type yes to go on, anything
   else to stop"; only `yes` (any case, spaces trimmed) goes on, end of input is no, and no ends with exit 4 and
   "Stopped. Nothing was written." In the guided screens a separate "replace the software?" screen asks, with "no"
   chosen at first.
4. **No back or quit during a write.** Esc and q stop the wait for the pedal (nothing was sent), but once a write is
   under way they only show, in amber, "do not unplug: your pedal is being updated". In both views a first Ctrl-C
   during a write does the same; a second one ends the program, as Python's Ctrl-C does, with the resume note: the
   pedal may not start yet, run the same command again and it continues where it stopped, and where the backup is.
5. **A new answer after a failed write.** "Try again" after a failed write goes back to the confirmation screen, and
   the end screen says the pedal may be partly updated.
6. **Boot area checks.** A layout is named by the CRC-32 of its boot area: the old head (M-VAVE V16, V17 and V20),
   `[0, 0x4000)` with CRC-32 `0x5A2121FF` and the app area in `[0x4000, 0xA5000)`; M-VAVE's V22/V23 head, `[0, 0x6000)`
   with `0xB19D96A1` and the app area in `[0x6000, 0x9F000)`. Any other head is refused. An official package's or a
   backup's boot area must be the pedal's byte for byte, and an app area must end at or below its layout's limit. A
   rescue image's head `[0, 0x4000)` must be the pedal's, and the image must be whole 4 KiB sectors ending in
   `(0x4000, 0xFF000]`. In the recovery mode the hello's boot CRC-32, base and limit must name a known layout before
   the leave is sent.
7. **Chip checks.** INQUIRY must answer `WL82` and `UBOOT1.00`. The chip key, read through JieLi's cipher, must be
   `0x980F`, and the flash 1 MiB. An install also requires the flash id `0xEB6014` or `0x856014`.
8. **Only the allowed commands.** Without a write window the only commands are memory write (only into the loader's
   RAM, `[0x1C02000, +24064)`), jump, read key, online device, USB buffer, read flash and run-app. Erase sector and
   write flash need the window, and each must be sector-aligned and inside it. Chip erase (`FB02`) and key burn
   (`FC12`) cannot be sent at all. In the recovery mode only hello (1) and leave (6) are sent, the leave only in state
   0 or 6, only the vendor requests `0x42`, `0x43` and `0x44` at their fixed lengths, every frame 4608 bytes in one
   transfer with no zero-length packet, and every reply is checked (`SBR2`, its CRC-32, the echoed command and tag,
   the protocol's constants).
9. **Pinned files.** JieLi's `wl82loader.bin` must have SHA-256 `d41da612…5376` and 24064 bytes. The app area to
   install is the release pin's by default (`firmware/apps/gamut/release.sha256`, compiled into the program). Another
   one given with `--gamut FILE` or "a file of my own" must pass `tools/pd40_install.py`'s `load_image` checks (whole
   4 KiB sectors that fit every layout's app area, the area head, the entry, every file's CRC, a `BlackBox_`
   identity), and is named a "custom image, not the release" wherever it is shown. An official package must
   pass every CRC of `pocketx_fw.package_checks` and be one of M-VAVE's BlackBox packages (identity below 900). A
   backup to restore must be exactly 1 MiB, and its app area one the boot loader would start.
10. **Each sector verified, and runs that resume.** For each 4 KiB sector that differs: erase, write in 512-byte
    pieces, read back and compare, up to 3 times. When the pedal leaves the bus the run waits for it again, up to
    `--attempts` (10) times, and a rerun writes only the sectors that still differ.
11. **The waits.** A rescue waits for the chip's USB boot state with no time limit, polling every 50 ms, and claims it
    the moment it appears: a pedal that restarts in a loop is in that state about 44 s out of every 70 s. An install
    waits as long for the boot state or the recovery mode, and after the leave waits for the boot state. The Python
    tool gives up 10 s after the leave (`LEAVE_WAIT`), but on the owner's pedal on 24 November 2026 the boot state
    appeared 70,056 ms after the leave and the install went on (one open probably blocked for about a minute). The port
    waits 75 s after the leave, so that the run the owner saw succeed also succeeds here; it sends nothing while it
    waits. After the leave it still tells a pedal that stayed in the recovery mode (exit 5) from one that left and did
    not come back (exit 3).
12. **The hints.** After 30 s of looking: "Still looking. Plug straight into this computer, no hub.", then "Leave it
    plugged in: undertone catches it as it restarts." for a rescue or "Hold all three until its screen says RECOVERY."
    for an install. On Windows the wait adds "If Windows offers to format a drive, click Cancel". A problem is told in
    the plain words of `Guide.failed`, and the tool's own line goes to the log and to the screen at the end.
13. **Rights.** On macOS and Linux the program starts itself again under `sudo` with the chosen task, after the
    "undertone needs your password" screen. On Windows it needs an administrator.
14. **Exit codes.** 0 done, 1 a setup problem or a failed transfer, 2 refused by a check, 3 the boot state did not
    appear after the leave, 4 not confirmed, 5 the pedal stayed in the recovery mode, 130 stopped.

## The app

`app/` builds `Undertone.app`, the guided screens in a window instead of a terminal, for people who never open one. It is
a second program beside `undertone`, in a workspace of its own (`app/Cargo.toml`), so that Rune, the GPU-drawn Rust UI
framework it uses, never enters the program's build, its lock or its size budget. Rune is pre-release: the app pins a
revision of its `dev` branch and the patches that revision's own workspace carries.

- **The app never runs as root, and the program is not rewritten.** The window starts `undertone --serve ADDR --token T`
  (hidden from `--help`). That is the same `Guide` over the same protocol, behind a view that sends each `Screen` as one
  JSON line and reads the person's choice back (`undertone/src/tui/serve.rs`, the messages in `tui/wire.rs`, a file built
  into both programs). Every rule below is therefore kept by the code that kept it, and the tests of the rules run
  through it too.
- **The password.** The window starts the program as the person first: the menu and the "undertone needs your password"
  screen are the guide's own. When the guide asks to start again with the chosen task, the program says so in its last
  message and the window raises the system's own dialog to start it as `--serve ... --start TASK`: on macOS
  `osascript` with administrator privileges, on Linux `pkexec` (it needs the polkit agent that a desktop session runs),
  on Windows User Account Control, through PowerShell's `Start-Process -Verb RunAs` (the script goes in as an encoded
  command, so no quoting can change it). On macOS and Linux the program gets SUDO_USER, SUDO_UID and SUDO_GID, so that
  backups are handed back to the person as they are under `sudo` (rule 2); on Windows, where the administrator may be
  another account, it gets `--backups`, the person's own `OpenPocket-rescue` folder. A closed dialog is told (macOS
  `-128`, `pkexec` exit 126, UAC's 1223), and nothing was sent to the pedal; so is a program that could not be started.
  On Windows the guide's own screen is "undertone needs your permission" in place of the one for a terminal, which can
  only tell the person how to open an administrator's prompt. On macOS and Linux the window refuses to start as an
  administrator a program that other users can write or that belongs to a user other than the person or root. On
  Windows it has no such check: the person unpacks the folder where they choose, and UAC names the file it starts.
- **The link.** The window listens on `127.0.0.1` and the helper connects out, so nothing but what the window started can
  answer an administrator's program. The helper says a one-time 128-bit token first; the window closes any other
  connection and stops listening once the helper is in. The helper takes only a loopback address.
- **An answer belongs to its screen.** Each screen and each run of a tool has a number, and an answer counts only with that
  number. A second click on "yes, replace it", or one on a screen that has gone, answers nothing (rule 3). The window
  stops offering a choice after the first answer.
- **No back or quit during a write (rule 4).** The window shows no way back while a write is under way, and the helper
  ignores one that arrives. If the window is closed during a write the helper finishes it; the next screen it would ask
  ends the guide, with the backup in `~/OpenPocket-rescue`.
- **Signing.** The app is signed ad hoc, as the terminal program is: macOS asks the person to open it once from
  System Settings, Privacy & Security. Developer ID signing is not part of this stage.

The app comes for each system as a folder with the window and the program beside it: `Undertone.app` on a Mac
(`app/bundle.sh`, the window and the program each joined with `lipo` for both kinds of Mac), `Undertone/` with
`Undertone.exe` and `undertone-helper.exe` on Windows, and `Undertone/` with `Undertone` and `undertone-helper` on Linux
(`app/package.sh`; the program is the static musl one, the window is built on Ubuntu 24.04 and needs its glibc or a
newer one, and a Vulkan driver). The helper is not named `undertone` there because Windows' disks do not tell it from
`Undertone`. CI builds each (jobs `app`, `app-linux`, `app-windows`) and keeps it as a workflow artifact; the release
workflow's `app` job puts each in the release. The installer's Rescue card offers a system's app only when
`app/offered.txt` names it, which the owner does after trying the app on a pedal on that system; none is offered yet.
Windows runs the guide's Windows route, which still refuses an install (below). Nothing here has run on a real pedal.

## The editor

The app's "edit my sound" screens change a running Gamut pedal over USB MIDI, as `docs/editor.html` does in a browser:
its sound block by block, its 52 presets, the NAM models and cabinet responses it holds, and the MIDI numbers it
answers. It needs no password (MIDI needs none), so it runs in the app's own process and never in the helper, and it
holds the pedal's MIDI ports while it is open: the app makes no status look then, and a look waits for it to close.

- **The library is a port, and the JavaScript is its specification.** `editor/` ports `docs/pxedit.js` (`editor.rs`
  and `presetfile.rs`), `pxnam.js` (`nam.rs`), `pxir.js` (`ir.rs`) and `pxmidi.js` (`midimap.rs`), over the same
  `Midi` and `Link` traits as the update. `tests/fixtures/record_editor.mjs` runs the page's `Editor`, unchanged, against
  the simulated pedal of `tests/edsim.c` (the firmware's own editor code, preset store and catalogue) and records every
  message each operation sent and received; `record_editor_pure.mjs` records what the model, cabinet and MIDI functions
  return, to the bit. The Rust side must send the same messages and give the same answers (`editor/tests/editor.rs`,
  `pure.rs`). CI records both again and fails if a fixture changed.
- **Nothing is written to the pedal's flash without a "yes" to that change.** What plays at once and is gone at
  power-off (a knob, a block switched on, a new order, a sound loaded from a file, playing another preset) needs none.
  Saving a sound into a slot, putting a slot back to its factory sound, writing or erasing a model or a cabinet each
  take a `Replace` (`editor/src/session.rs`), which only `Replace::new(write, "yes")` makes and which the change it
  names uses up. The window asks with the question `Session::question` words, and only its "yes, write it" button sends
  the answer (`app/src/editwork.rs`).
- **One long operation at a time.** The pedal's thread (`editwork.rs`) owns the ports and does what the window asks in
  turn, with the progress of a model or cabinet write on the screen. A knob dragged sends only its last value.
- **The models are levelled here.** `nam.rs` runs the model on `docs/nam_di.wav` (built into the app) as
  `tools/nam_level.py` does, so every model is stored at the same loudness, in 64-bit floats rounded to 32-bit at every
  store, as the JavaScript's `Float32Array` does.
- **Not here yet.** Learning a mapping from a controller plugged into the computer (the link carries SysEx only), the
  USB audio settings, exporting a preset to a file, a file dialog (a path is typed or a file dropped), and the editor on
  Linux (no MIDI there).

## Updating over USB MIDI

A pedal that runs (Gamut, or M-VAVE's firmware) can be updated without its USB boot state and without a password: the
pedal is a USB MIDI device, and docs/pxota.js (the installer page's update) already speaks to it. `protocol/src/ota.rs`
is that file in Rust, and `protocol/src/pkg.rs` is docs/pxpkg.js (package identity, the image the pedal reads, the checks
of an official package and of Gamut's own against its manifest). Like the rest of the protocol crate they have no
system code: the computer's ports and clock come in through the `Midi` and `Link` traits, and `undertone/src/midi.rs` is
the one place that knows `midir`.

- **The JavaScript is the specification.** `protocol/tests/fixtures/record_midi.mjs` runs `docs/pxota.js` and
  `docs/pxpkg.js` unchanged and writes `midi.json`: 77 answers of the pure functions and 42 sessions. A session is a
  whole operation (a status look, an update, a rescue that waits for a restarting pedal, a resume, the way back, a dry run)
  against the simulated pedal of `tests/devsim.c`, which runs the firmware's own update code and loader, or against a
  scripted pedal for the refusals the simulator cannot make. Each session records the ports as listed, every message
  sent (a long one as its SHA-256 prefix), every message that came back and the clock. `protocol/tests/midi.rs` plays
  each recording against the Rust `Updater` on a fake clock and requires the same messages in the same order, the same
  steps and the same ending, word for word. CI records again and fails when the JavaScript changed.
- **Dry run first, and a `Go`.** `Updater::dry_run` sends the identity and product questions only. Every function that
  can write takes a `Go`, which `Go::new` makes only from a clear dry run of that package on that pedal and the answer
  "yes"; it carries the SHA-256 of the image the dry run checked, and another image is refused before a byte is sent.
  A model mismatch and a flash head the update loader cannot write behind are never lifted. A newer official firmware
  than this code knows is lifted only by the person's confirmation.
- **Which package.** The program takes the package for the pedal's model from the site's `manifest.json` (UNDERTONE_SITE
  names another folder or address, for a build under test), downloads it with the computer's `curl`, and checks size,
  SHA-256, identity (`Model_9NN`) and the UFW structure before it sends anything.
- **In the screens.** The menu of the app offers "update gamut on my running pedal" (the terminal menu is unchanged: its
  frames are compared with Python's), and `undertone --serve ... --start update` opens on it. It looks, shows what the
  pedal runs and what the update is, asks "replace the software?", and only a yes starts the write. The status bar of
  the window reads `undertone pedal --json` (read-only, no password): gamut, official, loader, boot or none.
- **Tested against the simulated pedal.** `protocol/tests/devsim.rs` (CI builds devsim and the fixtures, then runs it with
  `--ignored`) updates a stock Pocket X to Gamut through the real Rust `Updater` and checks that the pedal comes back as
  Gamut and that its user data survives. Nothing here has run on a real pedal.
- **Not yet:** an update that stopped halfway (the pedal waits in its update loader) is told and left to the installer
  page, and Windows and Linux are later stages.

## Builds

| Target | Built on | Tests run | Notes |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | macOS 15, Intel | no | cross-built; the runner cannot run it |
| `x86_64-apple-darwin` | macOS 15, Intel | yes | libusb built in; links only macOS's own frameworks |
| `x86_64-unknown-linux-musl` | Ubuntu 24.04, x86_64 | yes | static: runs on any distribution |
| `aarch64-unknown-linux-musl` | Ubuntu 24.04, arm64 | yes | static |
| `x86_64-pc-windows-msvc` | Windows Server 2025 | yes | the C runtime linked in (`.cargo/config.toml`) |

`.github/workflows/undertone-cli.yml` runs on a pull request or a push to main that touches this folder, and by hand.
It checks the format and clippy once, then builds each target natively on its own runner, runs the tests where the
runner can, builds the release program, and fails when it is over the size budget or, on Linux, not static. The Macs
are Intel runners, in this workflow and in the release's: GitHub often starts no hosted Apple silicon runner for a job,
and cancels it after 15 minutes. Locally, build only for this computer: `cargo test` and `cargo build --release` in
this folder.

Linux uses musl so that one file runs on every distribution. libusb's Linux code needs four kernel headers that musl's
compiler does not see (`linux/types.h`, `linux/netlink.h`, `linux/magic.h`, `asm/types.h`); CI adds the runner's
kernel header folders after musl's own.

## Rights and drivers

### macOS

macOS keeps its mass-storage driver on the chip's USB boot state, and libusb needs root to take the
interface, as the owner's runs with the Python tool showed. The program asks for the password through `sudo` and
starts itself again as root, as `tools/undertone.py` does. M-VAVE's recovery mode is a vendor interface that no macOS
driver holds. No Homebrew and no libusb install are needed any more.

### Linux

Untested with the Python tool too. The kernel's `usb-storage` driver holds the boot state, so the program
needs root to detach it, through `sudo` as on macOS.

### Windows

`tools/uboot_rescue.py` needs no driver on Windows, and neither does this program. Windows keeps its own mass-storage
driver on the pedal, and an administrator may send any SCSI command through it (`IOCTL_SCSI_PASS_THROUGH_DIRECT`). The
tool finds the pedal by asking each disk and drive letter for INQUIRY, which only reads. So there is no Zadig, no WinUSB
and no libusb on Windows; libusb could not even reach the pedal there without replacing Windows' driver, which is why
the program does not use it on Windows. What a Windows user must do: run the program as an administrator, and click
Cancel if Windows offers to format a drive. The program can guide the first itself: started without the right, it asks
Windows to start it again as administrator (`ShellExecuteW` with `runas`, the standard Windows prompt), instead of the
Python tool's instructions for an administrator's Command Prompt. Opened by a double-click, it waits for Enter at the
end so that its window does not vanish. An install stays macOS and Linux only, as in the Python tool (`undertone
install` on Windows says so and sends nothing), because M-VAVE's recovery mode has not been tried on Windows; it is a
WinUSB device, so libusb might reach it there without Zadig, but that needs a Windows test with a real pedal first.

## Signing, Gatekeeper and SmartScreen

The Python command runs through a signed interpreter, so neither macOS nor Windows questions it. An unsigned program
downloaded with a browser is questioned:

- **macOS.** On Apple silicon the linker signs the program ad hoc, which lets it run, but a file downloaded with a
  browser, or unzipped from such a download, carries the quarantine mark. Gatekeeper then refuses to open it: "Apple
  could not verify “undertone” is free of malware". The person must open System Settings, Privacy & Security, and
  click Open Anyway, or run `xattr -d com.apple.quarantine undertone` once. A file downloaded with `curl` has no mark.
  Signing with a Developer ID and notarizing (Apple Developer Program, a yearly fee) removes the prompt.
- **Windows.** A downloaded unsigned `.exe` makes SmartScreen show "Windows protected your PC"; the person must click
  More info, then Run anyway. On a Windows 11 PC with Smart App Control turned on, an unsigned program is blocked with
  no way to run it. Authenticode signing (a code-signing certificate, or Microsoft's Trusted Signing service for a
  monthly fee) removes Smart App Control's block; SmartScreen still warns until the signed program builds reputation.

Signing needs an account and a certificate that only the owner can take out; it is not part of these stages. Until
then the guide must give the macOS and Windows steps above, and the Python command stays offered beside the program.

## Size

The budget is 4 MiB for one release program; CI fails above it. With libusb built in and the screens, it is about 1.1
MiB on macOS (Apple silicon), stripped. The release profile optimizes for size, with link-time optimization, one codegen
unit and the symbols stripped.

## Tests

- **The same transfers as Python.** `protocol/tests/fixtures/record.py` runs `tools/uboot_rescue.py` and
  `tools/uboot_install.py`, unchanged, against the Python tests' simulated pedals (`tests/uboot_sim.py`,
  `tests/recovery_sim.py`, the bus of `tests/test_uboot_install.py`) and writes every transfer, every log line, the
  result and the flash the pedal ends with to `transcripts.json`. `protocol/tests/transcripts.rs` runs the same
  scenarios, with the same inputs, through the port and the ported simulators, and must match all four byte for
  byte: the rescue's read-only run, its restore, its resume after the pedal drops off the bus, and the install's dry
  run and write on each flash layout, from the boot state and from the recovery mode. CI records the transcripts again
  and fails when they changed, so a change to the Python tools cannot leave the port behind unnoticed. Test images are
  noise and `tests/fw_layouts.py`'s images, never M-VAVE's files.
- **Packages read as Python reads them.** `protocol/tests/packages.rs` compares, for good, damaged and foreign
  packages, the identity, every CRC check in order, and what the rescue and the install make of each, word for word
  (`packages.json`, from the same script).
- **The safety rules.** `protocol/tests/safety.rs`: nothing is erased or written without a `Confirmed`; only "yes"
  makes one; a confirmation for one file writes no other; a run that wrote, or a check that only identified the
  pedal, cannot be confirmed; the backup is saved before the image is compared; a wrong chip key, flash size, vendor,
  flash id, head or boot area is refused before any erase; no erase or write outside the window; the recovery mode
  never gets a write command, nor a leave after a bad hello or in another state; the two failures after the leave are
  told apart, and the owner's 70-second leave is waited for.
- **The real pedal's bytes.** The hello and leave frame headers of the owner's dry run
  (`534255320100000001000000000000000000000000000000` and `534255320600000002000000000000000000000000000000`) and the
  hello reply its reply buffer held, which reads as the V22/V23 head; the simulated recovery mode answers with that
  reply byte for byte.
- **The simulated pedals** (`protocol/src/sim.rs`, behind the `sim` feature for the program's own tests) are ports of
  `tests/uboot_sim.py` (NOR flash that a write can only clear, an erase that sets a sector to `0xFF`, the loader's 3 s
  watchdog on a fake clock, a pedal that drops off the bus after N commands), of `tests/recovery_sim.py`'s hello and
  leave packet by packet, of the bus that `tests/test_uboot_install.py` puts the pedal on, and of the image and package
  builders `tests/fw_layouts.py` and `tools/pxpkg.py`.
- **The commands as a person runs them.** `undertone/src/tests.rs` runs `rescue` (check, yes, restore), a rescue
  answered no, a refused rescue with its advice, the way back to M-VAVE's firmware through the recovery mode, and a
  check, and must show the same window as `tools/undertone.py` (times and paths aside), end with the same exit code,
  send the same transfers and leave the same flash (`commands.json`, from the same script). The Python goldens
  describe the macOS and Linux route, so the tests set `Ctx.windows` to false and every runner takes that route; the
  Windows route (no install, the "click Cancel" hint, a wait on the boot state only) has no test yet.
- **The update over MIDI.** `protocol/tests/midi.rs` and `protocol/tests/devsim.rs` ([Updating over USB
  MIDI](#updating-over-usb-midi)), and `protocol/tests/consent.rs`: a seeded property test (400 cases of pedal identity,
  package, answer and newer-firmware confirmation) that a dry run and its answer send only the two questions, that a
  `Go` exists only for a "yes" to a clear dry run, and that a `Go` refuses every image but the one checked, with nothing
  sent. `undertone/src/tui/tests.rs` walks the guide through a look, a "no" and a missing pedal with a stand-in pedal.
- **The app's link.** `undertone/src/tui/serve_tests.rs` runs the guide on a thread against the simulated pedal and plays
  the window on a real local connection: a rescue from the menu to the written pedal, the restart for the password, the
  start after it, a loopback-only address, and a seeded property test (80 runs, random choices, keys no screen offered,
  stale "yes" answers) that no erase or write reaches the pedal unless "yes, replace it" was chosen in that run.
  `app/` tests the window's side: the token, the hand-over of answers, the password dialog closed, a hang-up, a tap on a
  choice, the shell and AppleScript quoting.
- **The editor.** `editor/tests/editor.rs` and `pure.rs` replay the recorded JavaScript (above); `editor/tests/consent.rs`
  is a seeded property test (40 runs of 150 steps) against a stand-in pedal that counts the messages that write flash: it
  rises only for a change answered "yes" to that very change, and never for an edit that plays at once. `app/` tests the
  window's side: a setting stepped, the question and its "yes" and "no", playing a sound over unsaved changes, leaving.
- **The screens.** `undertone/src/tui/tests.rs` composes every screen of the guided flows, and each tool screen with
  each status, in truecolor, 256 and 16 colours, dark, light and unknown themes, Unicode and ASCII, at 62 x 24, 80 x 24
  and 100 x 30, and requires the same rows, styles and escape codes as `undertone_screens.compose` (`frames.json`); the
  terminal view's colours must be those codes. Each guided flow (the rescue, a rescue answered "not now", one that
  cannot be fixed, a failed write that needs a new yes, the install, the check, the password, back and quit), driven by
  the same choices against the same simulated pedal, must walk through the same screens, progress and outcomes to the
  same end (`guided.json`), each edited text read as the Python text it stands for. Every screen of those flows must
  also fit an 80 x 24 terminal with no wrapped line.
- **The real program in a pseudo-terminal.** Built with the `sim` feature and started with `UNDERTONE_SIM=rescue`,
  `install` or `check`, the program runs its guided screens against the simulated pedal, slowed a little. Keys sent
  through a pseudo-terminal drive it by hand, and the terminal's own answer to the theme question decides dark or light;
  no script for this is kept in this folder. The feature is never in a release.

Nothing here runs on a real pedal. Each stage's pull request says what the owner should check on a pedal and on
Windows.

## Release

The `program` job of `.github/workflows/release.yml` builds the release programs, one Mac program for both kinds of
Mac (`lipo`), and `.github/scripts/assets.mjs` adds them to the release's files with their checksums,
`undertone-SHA256SUMS`, and to the site at `undertone/`. A system whose build does not finish is left out and the
release goes on. The installer's Rescue card reads `undertone/SHA256SUMS` and offers the programs it lists, the
visitor's system first, beside the kit and below it, as untried on a pedal. `docs/RESCUE.md` ("undertone as one
program") says how to start each one, with the Gatekeeper and SmartScreen steps. The kit stays the Python command's,
with one more page in its `README.txt` about the program; the kit's number went up for that. Run by hand, the release
workflow builds the programs and keeps them as workflow artifacts, and publishes nothing.

## Stages

Each is its own pull request, complete and green, stacked on the one before while that one waits to merge:

1. This design, the workspace and the CI.
2. The protocol library: the framing, the commands, the checks and the plans, with the byte-for-byte tests, the safety
   tests and the simulated pedals. The write cannot be reached without a `Confirmed`.
3. The program's USB transports (libusb on macOS and Linux, SCSI pass-through on Windows), the rights each system
   needs, and the commands `rescue`, `install` and `check` with the Python command's plain output and questions.
4. The guided screens over that protocol, with the Python screens' states, copy and look: one screen at a time, the
   pulse on the three buttons to hold, the spinner and the thin progress bar, truecolor with 256- and 16-colour
   fallbacks, `NO_COLOR`, ASCII glyphs where Unicode cannot be shown, `UNDERTONE_NO_MOTION`, centred in about 60
   columns.
5. The release: the programs of the matrix with SHA-256 sums from the release workflow (built by hand or on a branch,
   never published by it), the rescue kit and the site offering the program beside the Python launcher (a new kit
   number with its pin refreshed), and `docs/RESCUE.md` and the installer's Rescue card updated. The Python command
   stays the fallback until the owner has proven the program on a real pedal.
