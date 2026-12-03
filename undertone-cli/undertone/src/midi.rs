// SPDX-License-Identifier: GPL-3.0-only
//! This computer's USB MIDI ports for `undertone_protocol::ota`: CoreMIDI on macOS, WinMM on Windows (through midir).
//! Nothing here decides anything about the pedal; it lists ports, opens a pair and moves SysEx messages.
use undertone_protocol::ota::{Link, Midi, PortInfo};

/// The ports of this computer, or what to say when it has none to offer.
pub fn system() -> Box<dyn Midi> {
    #[cfg(any(target_os = "macos", windows))]
    return Box::new(real::System::new());
    #[cfg(not(any(target_os = "macos", windows)))]
    return Box::new(Unsupported);
}

/// Linux has no MIDI here yet (it needs the ALSA library, which this program does not carry): no ports, so every look
/// ends in "no pedal found".
#[cfg(not(any(target_os = "macos", windows)))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows)))]
impl Midi for Unsupported {
    fn inputs(&mut self) -> Vec<PortInfo> {
        vec![]
    }
    fn outputs(&mut self) -> Vec<PortInfo> {
        vec![]
    }
    fn open(&mut self, _: &PortInfo, _: &PortInfo) -> Result<Box<dyn Link>, ()> {
        Err(())
    }
    fn now(&self) -> u64 {
        0
    }
    fn sleep(&mut self, _: u64) {}
}

#[cfg(any(target_os = "macos", windows))]
mod real {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

    use super::{Link, Midi, PortInfo};

    const CLIENT: &str = "undertone";

    /// midir names a port by a string; the updater wants a number that stays the same for the same port.
    fn number(id: &str) -> u64 {
        let mut h = DefaultHasher::new();
        id.hash(&mut h);
        h.finish()
    }

    pub struct System {
        start: Instant,
    }

    impl System {
        pub fn new() -> System {
            System { start: Instant::now() }
        }
    }

    fn input() -> Option<MidiInput> {
        let mut i = MidiInput::new(CLIENT).ok()?;
        i.ignore(Ignore::None);
        Some(i)
    }

    impl Midi for System {
        fn inputs(&mut self) -> Vec<PortInfo> {
            let Some(i) = input() else { return vec![] };
            i.ports()
                .iter()
                .filter_map(|p| {
                    Some(PortInfo {
                        name: i.port_name(p).ok()?,
                        id: number(&p.id()),
                        connected: true,
                    })
                })
                .collect()
        }

        fn outputs(&mut self) -> Vec<PortInfo> {
            let Ok(o) = MidiOutput::new(CLIENT) else { return vec![] };
            o.ports()
                .iter()
                .filter_map(|p| {
                    Some(PortInfo {
                        name: o.port_name(p).ok()?,
                        id: number(&p.id()),
                        connected: true,
                    })
                })
                .collect()
        }

        fn open(&mut self, from: &PortInfo, to: &PortInfo) -> Result<Box<dyn Link>, ()> {
            let i = input().ok_or(())?;
            let o = MidiOutput::new(CLIENT).map_err(|_| ())?;
            let ip = i.ports().into_iter().find(|p| number(&p.id()) == from.id).ok_or(())?;
            let op = o.ports().into_iter().find(|p| number(&p.id()) == to.id).ok_or(())?;
            let (tx, rx) = mpsc::channel();
            let rx_conn = i
                .connect(
                    &ip,
                    CLIENT,
                    move |_, bytes, ()| {
                        if bytes.first() == Some(&0xF0) {
                            let _ = tx.send(bytes.to_vec());
                        }
                    },
                    (),
                )
                .map_err(|_| ())?;
            let tx_conn = o.connect(&op, CLIENT).map_err(|_| ())?;
            Ok(Box::new(Pair {
                _rx_conn: rx_conn,
                tx_conn,
                rx,
                from: from.id,
                to: to.id,
            }))
        }

        fn now(&self) -> u64 {
            self.start.elapsed().as_millis() as u64
        }

        fn sleep(&mut self, ms: u64) {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    struct Pair {
        _rx_conn: MidiInputConnection<()>,
        tx_conn: MidiOutputConnection,
        rx: Receiver<Vec<u8>>,
        from: u64,
        to: u64,
    }

    impl Link for Pair {
        fn send(&mut self, bytes: &[u8]) -> bool {
            self.tx_conn.send(bytes).is_ok()
        }

        fn drain(&mut self) {
            while self.rx.try_recv().is_ok() {}
        }

        fn read(&mut self, ms: u64) -> Option<Vec<u8>> {
            self.rx.recv_timeout(Duration::from_millis(ms)).ok()
        }

        fn lost(&self) -> bool {
            let listed_in = input().is_some_and(|i| i.ports().iter().any(|p| number(&p.id()) == self.from));
            let listed_out =
                MidiOutput::new(CLIENT).is_ok_and(|o| o.ports().iter().any(|p| number(&p.id()) == self.to));
            !(listed_in && listed_out)
        }
    }
}
