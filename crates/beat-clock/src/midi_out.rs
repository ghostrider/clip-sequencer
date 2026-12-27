//! The MIDI clock output port: opened by name, reopened when it disappears and comes back.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use midir::{MidiOutput, MidiOutputConnection};

/// Names of all MIDI output ports.
pub fn list_ports() -> Result<Vec<String>, String> {
    let out = MidiOutput::new("clip-sequencer list").map_err(|e| e.to_string())?;
    Ok(out
        .ports()
        .iter()
        .filter_map(|p| out.port_name(p).ok())
        .collect())
}

const POLL: Duration = Duration::from_millis(1000);

#[derive(Default)]
struct Shared {
    conn: Mutex<Option<MidiOutputConnection>>,
    /// Counts connections: a new one needs the song position.
    generation: AtomicU64,
    stop: AtomicBool,
}

/// Looking for ports and opening them may block, so a thread of its own does it; sending never waits for that.
pub struct MidiPort {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl MidiPort {
    pub fn open(name: String) -> Self {
        let shared = Arc::new(Shared::default());
        let thread = std::thread::Builder::new()
            .name("beat-clock-midi".into())
            .spawn({
                let s = shared.clone();
                move || supervise(&name, &s)
            })
            .expect("spawn beat-clock-midi thread");
        Self {
            shared,
            thread: Some(thread),
        }
    }
    pub fn connected(&self) -> bool {
        // Busy: being opened or closed.
        self.shared.conn.try_lock().is_ok_and(|c| c.is_some())
    }
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }
    pub fn send(&self, b: &[u8]) {
        let Ok(mut c) = self.shared.conn.try_lock() else {
            return;
        };
        if let Some(e) = c.as_mut().and_then(|c| c.send(b).err()) {
            log::warn!("clock: MIDI output failed: {e}");
            *c = None;
        }
    }
}

impl Drop for MidiPort {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

fn supervise(name: &str, s: &Shared) {
    let mut last_error = String::new();
    while !s.stop.load(Ordering::Relaxed) {
        let names = list_ports().unwrap_or_default();
        let open = s.conn.lock().unwrap().is_some();
        if open && !names.iter().any(|n| n == name) {
            log::warn!("clock: MIDI output {name:?} disappeared");
            let gone = s.conn.lock().unwrap().take();
            drop(gone);
        } else if !open {
            match connect(name) {
                Ok(c) => {
                    log::info!("clock: MIDI clock goes to {name:?}");
                    last_error.clear();
                    *s.conn.lock().unwrap() = Some(c);
                    s.generation.fetch_add(1, Ordering::Release);
                }
                Err(e) if e != last_error => {
                    log::warn!("clock: MIDI output {name:?}: {e}");
                    last_error = e;
                }
                Err(_) => {}
            }
        }
        std::thread::park_timeout(POLL);
    }
}

fn connect(name: &str) -> Result<MidiOutputConnection, String> {
    let out = MidiOutput::new("clip-sequencer").map_err(|e| e.to_string())?;
    let port = out
        .ports()
        .into_iter()
        .find(|p| out.port_name(p).as_deref() == Ok(name))
        .ok_or("not found")?;
    out.connect(&port, "clip-sequencer-clock")
        .map_err(|e| e.to_string())
}
