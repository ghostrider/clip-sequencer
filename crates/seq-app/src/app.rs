//! Wiring: starts the saver, the Resolume WebSocket task, the OSC sender, the clock input, the
//! REST health check and the engine task, and connects their channels.

use std::time::Duration;

use clock_in::{ClockEvent, ClockIn, ResolumeClock};
use resolume_client::osc::OscSender;
use resolume_client::rest::RestClient;
use resolume_client::{ws, ResolumeAddr};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::engine::{self, Aux, Engine, EngineCommand, EngineConfig, Outputs};
use crate::saver::{self, DebounceConfig, SaveEvent};
use crate::settings::ClockSourceKind;
use crate::storage::Storage;

pub enum ClockSource {
    /// MIDI input port name (substring).
    Midi(String),
    /// Ticks made at Resolume's tempo (SPEC §3.1). `midi_port` is kept for switching back to MIDI
    /// in Preferences.
    Resolume {
        midi_port: Option<String>,
    },
    /// The beat of the DJ's decks (SPEC §18). `midi_port` as above.
    Decks {
        midi_port: Option<String>,
    },
    /// The Ableton Link session (SPEC §18). `midi_port` as above.
    Link {
        midi_port: Option<String>,
    },
    /// Events from elsewhere (tests, simulations).
    Channel(mpsc::UnboundedReceiver<ClockEvent>),
    None,
}

pub struct AppConfig {
    pub resolume: ResolumeAddr,
    pub storage: Storage,
    pub engine: EngineConfig,
    pub clock: ClockSource,
    pub debounce: DebounceConfig,
    /// The bound UI server socket (see `ui_port::bind_ui`); `None` = no UI server.
    pub ui: Option<std::net::TcpListener>,
    /// The desktop shell's channel for window actions from the UI (`None` = browser only).
    pub shell: Option<mpsc::UnboundedSender<crate::server::ShellAction>>,
    /// Headless: the run's shutdown token, so the browser UI can quit the app (`None` = not allowed).
    pub quit: Option<tokio_util::sync::CancellationToken>,
    /// `--ffgl-dir`: Resolume's plugin folder for this run (FFGL plugin installer, SPEC §12.1).
    pub ffgl_dir: Option<std::path::PathBuf>,
}

/// Owns the MIDI clock input and switches the clock source and the MIDI port at runtime
/// (Preferences dialog). The Resolume tempo clock itself belongs to the engine, which feeds it.
pub struct ClockControl {
    tx: mpsc::UnboundedSender<ClockEvent>,
    input: std::sync::Mutex<Option<ClockIn>>,
    /// The source and the MIDI port (kept while the source is Resolume).
    state: std::sync::Mutex<(ClockSourceKind, Option<String>)>,
    commands: mpsc::UnboundedSender<EngineCommand>,
    data_dir: std::path::PathBuf,
    /// The clock all sources go through (SPEC §18).
    beat: std::sync::Arc<beat_clock::BeatClock>,
}

/// The clock's name for a source.
fn beat_source(source: ClockSourceKind) -> beat_clock::Source {
    match source {
        ClockSourceKind::Midi => beat_clock::Source::Midi,
        ClockSourceKind::Resolume => beat_clock::Source::Resolume,
        ClockSourceKind::Decks => beat_clock::Source::Decks,
        ClockSourceKind::Link => beat_clock::Source::Link,
    }
}

impl ClockControl {
    pub fn source(&self) -> ClockSourceKind {
        self.state.lock().unwrap().0
    }

    /// Switches between the MIDI clock and Resolume's tempo (SPEC §3.1), tells the engine and saves
    /// the choice in the settings.
    pub async fn set_source(
        self: &std::sync::Arc<Self>,
        source: ClockSourceKind,
    ) -> Result<(), String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let port = {
                let mut st = this.state.lock().unwrap();
                st.0 = source;
                st.1.clone()
            };
            this.restart_input(port.filter(|_| source == ClockSourceKind::Midi));
            let saved = crate::settings::Settings::update::<std::io::Error>(&this.data_dir, |s| {
                s.clock_source = source;
                Ok(())
            });
            let shifts = match &saved {
                Ok(s) => s.clock_shift_ms,
                Err(_) => crate::settings::Settings::load(&this.data_dir).clock_shift_ms,
            };
            this.beat.configure(|c| {
                c.source = beat_source(source);
                c.shift_ms = shifts.get(source);
            });
            saved.map(|_| ())
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("saving the settings failed: {e}"))?;
        log::info!("clock source set to {source:?}");
        let _ = self
            .commands
            .send(EngineCommand::ClockSourceChanged { source });
        Ok(())
    }

    /// Replaces the MIDI input (`None` = none). Blocking: dropping the old input joins its thread,
    /// so call it off the async workers.
    fn restart_input(&self, port: Option<String>) {
        let old = self.input.lock().unwrap().take();
        drop(old);
        let new = port.map(|p| ClockIn::spawn(p, self.tx.clone()));
        *self.input.lock().unwrap() = new;
    }

    /// Listens to `port` from now on (`None` = no clock input), tells the engine and saves the
    /// choice in the settings. With the Resolume source the port is only remembered.
    pub async fn set_port(self: &std::sync::Arc<Self>, port: Option<String>) -> Result<(), String> {
        let port = port.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
        let this = self.clone();
        let chosen = port.clone();
        tokio::task::spawn_blocking(move || {
            let midi = {
                let mut st = this.state.lock().unwrap();
                st.1 = chosen.clone();
                st.0 == ClockSourceKind::Midi
            };
            this.beat.configure(|c| c.midi_in = chosen.clone());
            if midi {
                this.restart_input(chosen.clone());
            }
            crate::settings::Settings::update::<std::io::Error>(&this.data_dir, |s| {
                s.midi_port = chosen;
                Ok(())
            })
            .map(|_| ())
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("saving the settings failed: {e}"))?;
        log::info!("MIDI clock port set to {port:?}");
        let _ = self.commands.send(EngineCommand::ClockPortChanged { port });
        Ok(())
    }
}

pub struct App {
    pub commands: mpsc::UnboundedSender<EngineCommand>,
    pub outputs: Outputs,
    pub engine_task: JoinHandle<()>,
    pub saver_task: JoinHandle<()>,
    /// Bound address of the UI server.
    pub ui_addr: Option<std::net::SocketAddr>,
    /// True once the first batch of live-deck thumbnails is cached (never without a UI server).
    pub thumbs_ready: tokio::sync::watch::Receiver<bool>,
    shutdown: tokio::sync::oneshot::Sender<()>,
    /// `<data-dir>/runtime.json`, written while the UI server runs.
    runtime_file: Option<std::path::PathBuf>,
    /// The MIDI clock input (`None` with `ClockSource::Channel`).
    pub clock: Option<std::sync::Arc<ClockControl>>,
    /// In-app update (SPEC §15): the start-up check is started by the runner.
    pub update: std::sync::Arc<crate::update_ctl::UpdateCtl>,
    /// Decks tab: the DJ deck source (stopped at shutdown, so it leaves the DJ network politely).
    pub decks: std::sync::Arc<deck_link::DeckHub>,
    /// The clock and its outputs (SPEC §18); stopped at shutdown.
    pub beat: std::sync::Arc<beat_clock::BeatClock>,
}

impl App {
    /// Stops the engine (running sequences end per their `after_last_pass`, SPEC §7.4), closes
    /// the Resolume connections and waits for the pending save.
    pub async fn shutdown(self) {
        let _ = self.shutdown.send(());
        drop(self.commands);
        let _ = self.engine_task.await;
        let _ = tokio::time::timeout(SAVE_FLUSH_LIMIT, self.saver_task).await;
        self.beat.stop();
        self.decks.stop();
        tokio::time::sleep(DECKS_GOODBYE).await;
        if let Some(path) = self.runtime_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Shutdown budget (M12 Phase C: the whole shutdown within ~2 s).
const WS_CLOSE_LIMIT: Duration = Duration::from_millis(300);
const SAVE_FLUSH_LIMIT: Duration = Duration::from_millis(1500);
/// Time for the deck source's goodbye on the network (StageLinQ exit, TCNet opt-out).
const DECKS_GOODBYE: Duration = Duration::from_millis(150);

pub fn start(cfg: AppConfig) -> anyhow::Result<App> {
    let (aux_tx, aux_rx) = mpsc::unbounded_channel();

    let (save_tx, mut save_rx) = mpsc::unbounded_channel();
    let (saver_handle, saver_task) = saver::spawn(cfg.storage.clone(), cfg.debounce, Some(save_tx));
    {
        let aux = aux_tx.clone();
        tokio::spawn(async move {
            while let Some(ev) = save_rx.recv().await {
                let _ = aux.send(match ev {
                    SaveEvent::Saved(_) => Aux::Saved,
                    SaveEvent::Failed(e) => Aux::SaveFailed(e),
                });
            }
        });
    }

    let ws = ws::spawn(cfg.resolume.ws_url());
    let osc = OscSender::new(&cfg.resolume.osc_target())?;

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    // Every source goes through the one clock (SPEC §18), which feeds the sequencer and the outputs.
    let (tx, clock_input) = mpsc::unbounded_channel();
    let (to_sequencer, sequencer_rx) = mpsc::unbounded_channel();
    let settings = crate::settings::Settings::load(cfg.storage.dir());
    let beat = {
        let (kind, port) = match &cfg.clock {
            ClockSource::Midi(p) => (ClockSourceKind::Midi, Some(p.clone())),
            ClockSource::Resolume { midi_port } => (ClockSourceKind::Resolume, midi_port.clone()),
            ClockSource::Decks { midi_port } => (ClockSourceKind::Decks, midi_port.clone()),
            ClockSource::Link { midi_port } => (ClockSourceKind::Link, midi_port.clone()),
            ClockSource::Channel(_) | ClockSource::None => (ClockSourceKind::Midi, None),
        };
        let osc = std::sync::Arc::new(OscSender::new(&cfg.resolume.osc_target())?);
        std::sync::Arc::new(beat_clock::BeatClock::spawn(
            beat_clock::Config {
                source: beat_source(kind),
                deck: settings.clock_deck,
                shift_ms: settings.clock_shift_ms.get(kind),
                midi_out: settings.clock_out.midi.clone(),
                midi_in: port,
                resync: settings.clock_out.resync,
            },
            clock_input,
            to_sequencer,
            move || {
                // Pressed now, released from another thread: the clock thread never waits.
                if let Err(e) = osc.resync_press() {
                    log::warn!("clock: Resync to Resolume: {e}");
                    return;
                }
                let osc = osc.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(resolume_client::osc::RESYNC_HOLD);
                    if let Err(e) = osc.resync_release() {
                        log::warn!("clock: Resync to Resolume (release): {e}");
                    }
                });
            },
        ))
    };
    let (clock_rx, clock, port, source, resolume_clock) = match cfg.clock {
        ClockSource::Channel(rx) => (rx, None, None, ClockSourceKind::Midi, None),
        source => {
            let rx = sequencer_rx;
            let (kind, port) = match source {
                ClockSource::Midi(port) => (ClockSourceKind::Midi, Some(port)),
                ClockSource::Resolume { midi_port } => (ClockSourceKind::Resolume, midi_port),
                ClockSource::Decks { midi_port } => (ClockSourceKind::Decks, midi_port),
                ClockSource::Link { midi_port } => (ClockSourceKind::Link, midi_port),
                _ => (ClockSourceKind::Midi, None),
            };
            if kind == ClockSourceKind::Midi && port.is_none() {
                log::warn!("no MIDI clock port selected (Preferences, or --midi-port): sequences will not advance");
            }
            let input = port
                .clone()
                .filter(|_| kind == ClockSourceKind::Midi)
                .map(|p| ClockIn::spawn(p, tx.clone()));
            let resolume_clock = ResolumeClock::spawn(tx.clone());
            let control = ClockControl {
                tx,
                input: std::sync::Mutex::new(input),
                state: std::sync::Mutex::new((kind, port.clone())),
                commands: cmd_tx.clone(),
                data_dir: cfg.storage.dir().to_path_buf(),
                beat: beat.clone(),
            };
            let control = std::sync::Arc::new(control);
            (rx, Some(control), port, kind, Some(resolume_clock))
        }
    };

    {
        let rest = RestClient::new(cfg.resolume.rest_base());
        let aux = aux_tx.clone();
        tokio::spawn(async move {
            loop {
                let ok = rest.product().await.is_ok();
                if aux.send(Aux::RestHealth(ok)).is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }

    let slot_aux = aux_tx.clone();
    let sync_aux = aux_tx.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let thumbs_dir = cfg.storage.dir().join("thumbs");
    let data_dir = cfg.storage.dir().to_path_buf();
    let (mut engine, outputs) = Engine::new(
        cfg.engine,
        osc,
        ws.commands.clone(),
        Some(saver_handle),
        cfg.storage,
        aux_tx,
    );
    engine.set_clock_port(port);
    engine.set_clock_source(source, resolume_clock);
    engine.set_beat_clock(beat.clone());
    engine.set_slot_reader(engine::spawn_slot_reader(
        RestClient::new(cfg.resolume.rest_base()),
        slot_aux,
    ));
    engine.set_seq_sync(crate::seq_sync::spawn(
        RestClient::new(cfg.resolume.rest_base()),
        ws.commands.clone(),
        sync_aux,
    ));
    let ws_events = ws.events;
    let engine_task = tokio::spawn(async move {
        engine::run(
            engine,
            engine::Inputs {
                clock: clock_rx,
                ws: ws_events,
                commands: cmd_rx,
                aux: aux_rx,
                shutdown: shutdown_rx,
            },
        )
        .await;
        // Without commands the WS task sends a Close frame and ends; don't wait for a WS task
        // that is between reconnect attempts.
        drop(ws.commands);
        let mut ws_task = ws.task;
        if tokio::time::timeout(WS_CLOSE_LIMIT, &mut ws_task)
            .await
            .is_err()
        {
            ws_task.abort();
        }
    });

    let (thumbs_ready_tx, thumbs_ready) = tokio::sync::watch::channel(false);
    let update = crate::update_ctl::UpdateCtl::new(
        data_dir.clone(),
        outputs.runtime.clone(),
        cfg.shell.clone(),
        cfg.quit.clone(),
    );
    // Decks tab: the source chosen last time (off by default), not connected until Connect. Its file copies go to the temp folder.
    let decks = deck_link::DeckHub::new(std::env::temp_dir().join("clip-sequencer-decks"));
    // Waveforms and grids of tracks seen on the decks, for the next time one is played (any player, any medium).
    decks.keep_tracks_in(data_dir.join("library").join("deck-waveforms"));
    deck_link::prolink::set_player(
        settings
            .prolink_player
            .unwrap_or(deck_link::prolink::DEFAULT_PLAYER),
    );
    deck_link::prolink::set_as_bridge(!settings.prolink_as_player);
    // Only chosen: the Decks tab's Connect starts it.
    // TCNet is no longer offered in the Decks tab (2026-12-31): Pro DJ Link reads the Pioneer gear directly.
    decks.choose(match settings.deck_source {
        deck_link::SourceKind::Tcnet => deck_link::SourceKind::Prolink,
        s => s,
    });
    let library = crate::library::Library::open(&data_dir);
    let deck_shifts = crate::deck_clock::DeckShifts::open(&data_dir);
    tokio::spawn(crate::deck_clock::follow(
        decks.clone(),
        library.clone(),
        deck_shifts.clone(),
        beat.clone(),
    ));
    let ui_addr = match cfg.ui {
        Some(std_listener) => {
            std_listener.set_nonblocking(true)?;
            let bound = std_listener.local_addr()?;
            let listener = tokio::net::TcpListener::from_std(std_listener)?;
            let rest = RestClient::new(cfg.resolume.rest_base());
            let ctx = crate::server::ServerCtx {
                commands: cmd_tx.clone(),
                structure: outputs.structure.clone(),
                runtime: outputs.runtime.clone(),
                thumbs: std::sync::Arc::new(crate::thumbs::ThumbCache::new(
                    thumbs_dir,
                    rest.clone(),
                )),
                rest,
                ui_port: bound.port(),
                ui_remote: bound.ip().is_unspecified(),
                shell: cfg.shell.clone(),
                quit: cfg.quit.clone(),
                data_dir: data_dir.clone(),
                ffgl_dir: cfg.ffgl_dir.clone(),
                thumbs_ready: std::sync::Arc::new(thumbs_ready_tx),
                clock: clock.clone(),
                luts: {
                    let commands = cmd_tx.clone();
                    crate::luts::LutLibrary::open(
                        &data_dir,
                        Some(Box::new(move |file_param, path: &str| {
                            let _ = commands.send(EngineCommand::SetLutFile {
                                file_param,
                                path: path.to_owned(),
                            });
                        })),
                    )
                },
                appearance: std::sync::Arc::new(
                    tokio::sync::watch::channel(crate::server::Appearance::from(
                        &crate::settings::Settings::load(&data_dir),
                    ))
                    .0,
                ),
                update: update.clone(),
                decks: decks.clone(),
                library,
                vlib: crate::vlib::VideoLibrary::open(&data_dir),
                deck_shifts,
                beat: beat.clone(),
                clock_out: std::sync::Arc::new(
                    tokio::sync::watch::channel(crate::server::ClockOut::from(&settings)).0,
                ),
            };
            tokio::spawn(async move {
                if let Err(e) = crate::server::serve(listener, ctx).await {
                    log::error!("UI server: {e}");
                }
            });
            Some(bound)
        }
        None => None,
    };

    let runtime_file = ui_addr.map(|mut addr| {
        // Read by the FFGL plugin on this computer: 127.0.0.1 also when the UI is open to others.
        if addr.ip().is_unspecified() {
            addr.set_ip(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
        }
        let path = data_dir.join("runtime.json");
        if let Err(e) = write_runtime_file(&path, addr) {
            log::warn!("{}: {e}", path.display());
        }
        path
    });

    Ok(App {
        ui_addr,
        thumbs_ready,
        runtime_file,
        commands: cmd_tx,
        outputs,
        engine_task,
        saver_task,
        shutdown: shutdown_tx,
        clock,
        update,
        decks,
        beat,
    })
}

/// `{ "pid", "ui_url", "started_at" }`, so other tools can find the running instance.
fn write_runtime_file(path: &std::path::Path, addr: std::net::SocketAddr) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = serde_json::json!({
        "pid": std::process::id(),
        "ui_url": format!("http://{addr}"),
        "started_at": crate::logging::utc_iso8601(std::time::SystemTime::now(), false),
    });
    std::fs::write(path, serde_json::to_vec_pretty(&body)?)
}
