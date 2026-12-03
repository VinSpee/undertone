// SPDX-License-Identifier: GPL-3.0-only
//! The Rust updater against the simulated pedal of tests/devsim.c, which runs the firmware's own update code and the
//! update loader (the OPEN-7 plan's "tested against the simulated pedal before a real pedal"). Run by CI after it builds
//! devsim and the fixtures: `UPDATERTEST_DIR` is the folder `tests/fixtures.py` wrote, holding `devsim` and the flashes
//! and packages; without it the test is ignored.
//!   python3 tests/fixtures.py DIR && cc -O1 -o DIR/devsim tests/devsim.c && UPDATERTEST_DIR=DIR cargo test -- --ignored devsim
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Stdin = Arc<Mutex<Option<ChildStdin>>>;

use undertone_protocol::ota::{Go, Link, Midi, Options, PortInfo, Step, Timing, Updater};
use undertone_protocol::pkg;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Default)]
struct Shared {
    /// The port pair's name and a number that changes when the device re-enumerates; None: no device.
    port: Option<(String, u64)>,
    epoch: u64,
    inbox: VecDeque<Vec<u8>>,
}

struct Sim {
    child: Child,
    stdin: Stdin,
    shared: Arc<Mutex<Shared>>,
    start: Instant,
}

impl Sim {
    fn new(dir: &Path, flash: &str, args: &[&str], dump: &Path) -> Sim {
        let mut child = Command::new(dir.join("devsim"))
            .arg(dir.join(flash))
            .args(args)
            .arg("--dump")
            .arg(dump)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("devsim starts");
        let out = child.stdout.take().unwrap();
        let stdin: Stdin = Arc::new(Mutex::new(child.stdin.take()));
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let s = shared.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let mut s = s.lock().unwrap();
                if let Some(name) = line.strip_prefix("#port ") {
                    s.epoch += 1;
                    s.port = (name != "none").then(|| (name.to_string(), s.epoch));
                } else if !line.starts_with('#') && !line.is_empty() {
                    s.inbox.push_back(unhex(&line));
                }
            }
        });
        let sim = Sim {
            child,
            stdin,
            shared,
            start: Instant::now(),
        };
        let begin = Instant::now();
        while sim.shared.lock().unwrap().port.is_none() {
            assert!(begin.elapsed() < Duration::from_secs(10), "devsim named no port");
            std::thread::sleep(Duration::from_millis(10));
        }
        sim
    }

    /// Closes the pedal's input, which makes it write its dump and end.
    fn finish(mut self) {
        self.stdin.lock().unwrap().take();
        let _ = self.child.wait();
    }
}

struct Ports(Arc<Mutex<Shared>>, Stdin, Instant);

impl Midi for Ports {
    fn inputs(&mut self) -> Vec<PortInfo> {
        self.0
            .lock()
            .unwrap()
            .port
            .iter()
            .map(|(name, id)| PortInfo {
                name: name.clone(),
                id: *id,
                connected: true,
            })
            .collect()
    }
    fn outputs(&mut self) -> Vec<PortInfo> {
        self.inputs()
    }
    fn open(&mut self, input: &PortInfo, _: &PortInfo) -> Result<Box<dyn Link>, ()> {
        Ok(Box::new(Pair {
            shared: self.0.clone(),
            stdin: self.1.clone(),
            id: input.id,
        }))
    }
    fn now(&self) -> u64 {
        self.2.elapsed().as_millis() as u64
    }
    fn sleep(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

struct Pair {
    shared: Arc<Mutex<Shared>>,
    stdin: Stdin,
    id: u64,
}

impl Link for Pair {
    fn send(&mut self, bytes: &[u8]) -> bool {
        if self.lost() {
            return false;
        }
        let mut w = self.stdin.lock().unwrap();
        w.as_mut()
            .is_some_and(|w| writeln!(w, "{}", hex(bytes)).and_then(|()| w.flush()).is_ok())
    }
    fn drain(&mut self) {
        self.shared.lock().unwrap().inbox.clear();
    }
    fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            if let Some(m) = self.shared.lock().unwrap().inbox.pop_front() {
                return Some(m);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn lost(&self) -> bool {
        self.shared
            .lock()
            .unwrap()
            .port
            .as_ref()
            .is_none_or(|(_, id)| *id != self.id)
    }
}

const FAST: Timing = Timing {
    after_upgrade: 50,
    after_step1: 50,
    loader_wait: 5000,
    step1_idle: 5000,
    step2_idle: 5000,
    after_write: 50,
    back_wait: 5000,
    per_request: 0,
    poll: 100,
    rescue_poll: 100,
    info: 600,
};

fn dir() -> PathBuf {
    PathBuf::from(std::env::var("UPDATERTEST_DIR").expect("UPDATERTEST_DIR names the folder tests/fixtures.py wrote"))
}

/// Updates the stock pedal of `stock` on the simulated pedal; returns what the pedal says it runs after, the steps and
/// the dump of its flash.
fn update(stock: &str, flash: &str, product: &str, answer: &str) -> Option<(String, Vec<String>, Vec<u8>)> {
    let dir = dir();
    let dump = std::env::temp_dir().join(format!("undertone-devsim-{}-{stock}.bin", std::process::id()));
    let sim = Sim::new(&dir, flash, &["--stock", stock], &dump);
    let bytes = std::fs::read(dir.join(format!("{product}.fwsc"))).expect("the package");
    let image = pkg::logical_image(&bytes);
    let mut midi = Ports(sim.shared.clone(), sim.stdin.clone(), sim.start);
    let mut u = Updater::new(&mut midi, FAST);
    let dry = u.dry_run(&image, product, false).expect("the dry run");
    let go = Go::new(&dry, answer)?;
    let mut steps = vec![];
    let done = u
        .install(
            &image,
            product,
            &mut |s: Step| {
                if !matches!(s, Step::Verify { .. } | Step::Write { .. }) {
                    steps.push(format!("{s:?}"));
                }
            },
            &Options::default(),
            &go,
        )
        .expect("the update");
    let now = u.identify(true).expect("the pedal is back");
    sim.finish();
    let flash = std::fs::read(&dump).expect("the dump");
    let _ = std::fs::remove_file(&dump);
    Some((format!("{done} / {}", now.id.text), steps, flash))
}

#[test]
#[ignore = "needs UPDATERTEST_DIR: see the top of this file"]
fn devsim_updates_an_official_pocketx_to_gamut_and_keeps_its_user_data() {
    let (said, steps, flash) = update("PocketX_016", "flash_old.bin", "PocketX_924", "yes").expect("a yes goes on");
    assert!(said.ends_with("PocketX_924"), "{said}");
    assert!(
        steps.first().is_some_and(|s| s.starts_with("Start")) && steps.last().is_some_and(|s| s.starts_with("Done")),
        "{steps:?}"
    );
    assert_eq!(
        &flash[0xC0000..0xC0010],
        b"STOCK USER DATA!",
        "the user area survives an update"
    );
}

#[test]
#[ignore = "needs UPDATERTEST_DIR: see the top of this file"]
fn devsim_is_left_alone_without_a_yes() {
    assert!(update("PocketX_016", "flash_old.bin", "PocketX_924", "no").is_none());
}
