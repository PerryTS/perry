//! GTK4 / Linux streaming media playback (`perry/media`) — GStreamer
//! `playbin` element.
//!
//! `playbin` is GStreamer's reference auto-pipeline: it picks the right
//! demuxer, decoder, and audio sink for the URI you hand it. Same
//! handle-based pattern as the AVPlayer macOS impl. State changes
//! and EOS arrive on the bus, which a glib::idle_add_local poller
//! drains every 100 ms (the same cadence as the macOS NSTimer poll).
//!
//! Lock-screen / system media-key integration (#366) goes through MPRIS
//! — the canonical Linux desktop spec exposed over D-Bus as
//! `org.mpris.MediaPlayer2.Player`. The MPRIS server runs on a dedicated
//! thread that blocks on its update queue; zruntime drives the connection.
//! D-Bus method calls
//! (Play / Pause / Seek …) post commands into a channel that the GLib
//! poll tick drains, so all GStreamer pipeline mutation stays on the
//! main thread (pipelines are stored in a thread_local).
//! `set_now_playing` and state changes push the other direction by
//! enqueuing onto that update queue.

use gstreamer::prelude::*;
use perry_ui::media::{Activity, Engine, MediaState, Players};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct NativePlayer {
    pipeline: gstreamer::Element,
    /// A seek sets the speed too, so each one needs it. The last one the pipeline took.
    rate: Cell<f64>,
    /// One the pipeline has not been asked for, because it seeks only once it has data.
    next_rate: Cell<Option<f64>>,
    signals: Rc<Signals>,
    /// The signals stop when it drops.
    _watch: Option<gstreamer::bus::BusWatchGuard>,
}

/// What the bus of the pipeline said.
#[derive(Default)]
struct Signals {
    ended: Cell<bool>,
    failed: Cell<bool>,
}

thread_local! {
    static PLAYERS: Players<NativePlayer> = const { Players::new() };
    static GST_INITIALIZED: RefCell<bool> = const { RefCell::new(false) };
    static POLL_TIMEOUT_INSTALLED: RefCell<bool> = const { RefCell::new(false) };
}

perry_ui::media_player!(PLAYERS, crate::gc::ensure_gc_scanner_registered);

// ---------------------------------------------------------------------------
// String helpers
// ---------------------------------------------------------------------------

use perry_ffi::copy_string_from_raw as str_from_header;

fn ensure_gst_init() {
    GST_INITIALIZED.with(|i| {
        if !*i.borrow() {
            // Idempotent — `gst::init` checks an internal "already
            // initialised" flag and returns Ok in that case.
            let _ = gstreamer::init();
            *i.borrow_mut() = true;
        }
    });
}

// ---------------------------------------------------------------------------
// Public FFI
// ---------------------------------------------------------------------------

pub fn create_player(url_ptr: *const u8) -> i64 {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return 0;
    }
    ensure_gst_init();

    let uri = if url.contains("://") {
        url.to_string()
    } else {
        let path = if url.starts_with('/') {
            url.to_string()
        } else {
            std::env::current_dir()
                .map(|p| p.join(&url).to_string_lossy().to_string())
                .unwrap_or_else(|_| url.to_string())
        };
        format!("file://{}", path)
    };

    let pipeline = match gstreamer::ElementFactory::make("playbin")
        .name("perry-media-playbin")
        .property("uri", uri.as_str())
        .build()
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[media] Failed to create playbin: {:?}", e);
            return 0;
        }
    };

    // Drive to PAUSED so the demuxer + decoder pick up duration metadata
    // before play() is ever called. PAUSED is the "ready to play" state
    // in GStreamer parlance.
    if pipeline.set_state(gstreamer::State::Paused).is_err() {
        return 0;
    }

    let signals = Rc::default();
    let watch = install_bus_listener(&pipeline, Rc::clone(&signals));

    let native = NativePlayer {
        pipeline,
        rate: Cell::new(1.0),
        next_rate: Cell::new(None),
        signals,
        _watch: watch,
    };

    let handle = PLAYERS.with(|p| p.insert(native));

    ensure_poll_timeout();
    handle
}

impl NativePlayer {
    /// Whether the pipeline took it.
    fn seek_at_rate(&self, position: gstreamer::ClockTime, rate: f64) -> bool {
        let sought = self.pipeline.seek(
            rate,
            gstreamer::SeekFlags::FLUSH | gstreamer::SeekFlags::KEY_UNIT,
            gstreamer::SeekType::Set,
            position,
            gstreamer::SeekType::None,
            gstreamer::ClockTime::NONE,
        );
        sought.is_ok()
    }

    /// From where it is, so the sound does not jump.
    fn apply_next_rate(&self) {
        let Some(position) = self.pipeline.query_position::<gstreamer::ClockTime>() else {
            return;
        };
        if let Some(rate) = self.next_rate.take()
            && self.seek_at_rate(position, rate)
        {
            self.rate.set(rate);
        }
    }
}

fn seconds(time: Option<gstreamer::ClockTime>) -> f64 {
    time.map_or(0.0, |time| time.nseconds() as f64 / 1e9)
}

impl Engine for NativePlayer {
    fn play(&self) {
        let _ = self.pipeline.set_state(gstreamer::State::Playing);
    }

    fn pause(&self) {
        let _ = self.pipeline.set_state(gstreamer::State::Paused);
    }

    fn seek(&self, seconds: f64) {
        let position = gstreamer::ClockTime::from_nseconds((seconds * 1e9) as u64);
        let sought = self.seek_at_rate(position, self.rate.get());
        // A live stream does not seek: it starts again when the pipeline does.
        if !sought && seconds == 0.0 && self.position() > 0.0 {
            let (_, current, pending) = self.pipeline.state(gstreamer::ClockTime::ZERO);
            let target = match pending {
                gstreamer::State::VoidPending => current,
                pending => pending,
            };
            let _ = self.pipeline.set_state(gstreamer::State::Ready);
            let _ = self.pipeline.set_state(target);
        }
    }

    /// `volume` of playbin goes from 0 to 10.
    fn set_volume(&self, volume: f64) {
        self.pipeline.set_property("volume", volume);
    }

    fn set_rate(&self, rate: f64) {
        self.next_rate.set(Some(rate));
        self.apply_next_rate();
    }

    fn position(&self) -> f64 {
        seconds(self.pipeline.query_position())
    }

    /// Known once the demuxer has read the headers.
    fn duration(&self) -> f64 {
        seconds(self.pipeline.query_duration())
    }

    fn activity(&self) -> Activity {
        if self.signals.failed.get() {
            return Activity::Failed;
        }
        self.apply_next_rate();
        // Any longer wait would stop the window while the player loads.
        let (_, current, _) = self.pipeline.state(gstreamer::ClockTime::ZERO);
        match current {
            gstreamer::State::Playing => Activity::Playing,
            gstreamer::State::Paused => Activity::Still,
            _ => Activity::Loading,
        }
    }

    fn take_ended(&self) -> bool {
        self.signals.ended.take()
    }
}

pub fn set_now_playing(
    _handle: f64,
    title_ptr: *const u8,
    artist_ptr: *const u8,
    album_ptr: *const u8,
    artwork_ptr: *const u8,
) {
    let title = unsafe { str_from_header(title_ptr) }.to_string();
    let artist = unsafe { str_from_header(artist_ptr) }.to_string();
    let album = unsafe { str_from_header(album_ptr) }.to_string();
    let artwork = unsafe { str_from_header(artwork_ptr) }.to_string();
    #[cfg(target_os = "linux")]
    mpris::push_now_playing(title, artist, album, artwork);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (title, artist, album, artwork);
    }
}

pub fn destroy(handle: f64) {
    if let Some(entry) = PLAYERS.with(|p| p.remove(handle)) {
        let _ = entry.pipeline.set_state(gstreamer::State::Null);
    }
}

// ---------------------------------------------------------------------------
// Bus listener (EOS / error / state changes)
// ---------------------------------------------------------------------------

fn install_bus_listener(
    pipeline: &gstreamer::Element,
    signals: Rc<Signals>,
) -> Option<gstreamer::bus::BusWatchGuard> {
    let bus = pipeline.bus()?;
    // `add_watch_local` calls the closure on the GLib main thread. The poll reads the signals.
    let watch = bus.add_watch_local(move |_bus, msg| {
        use gstreamer::MessageView;
        match msg.view() {
            MessageView::Eos(_) => signals.ended.set(true),
            MessageView::Error(_) => signals.failed.set(true),
            _ => {}
        }
        gstreamer::glib::ControlFlow::Continue
    });
    watch.ok()
}

// ---------------------------------------------------------------------------
// Poll timeout (100 ms tick)
// ---------------------------------------------------------------------------

fn ensure_poll_timeout() {
    let already = POLL_TIMEOUT_INSTALLED.with(|s| *s.borrow());
    if already {
        return;
    }
    POLL_TIMEOUT_INSTALLED.with(|s| *s.borrow_mut() = true);

    // glib::timeout_add_local fires on the main loop, same thread as
    // the GTK widgets. PLAYERS is a thread_local so this is safe.
    gstreamer::glib::timeout_add_local(std::time::Duration::from_millis(100), || {
        poll_tick();
        gstreamer::glib::ControlFlow::Continue
    });
}

fn poll_tick() {
    PLAYERS.with(|p| {
        p.poll(|_, _, sample| {
            // Every tick, not only on a change: the server starts with the
            // first `set_now_playing`, which can follow the last transition.
            #[cfg(target_os = "linux")]
            mpris::push_playback_status(sample.state);
            #[cfg(not(target_os = "linux"))]
            let _ = sample;
        });
    });
    #[cfg(target_os = "linux")]
    mpris::drain_commands();
}

#[cfg(target_os = "linux")]
mod mpris {
    //! D-Bus MPRIS server. Lazy-bootstrapped on the first
    //! `set_now_playing` call so apps that don't use Now Playing don't
    //! pay the zbus startup cost.
    //!
    //! The GLib thread owns the pipelines. D-Bus calls enqueue commands
    //! for poll_tick and the server thread publishes property updates.

    use super::{MediaState, PLAYERS};
    use std::collections::HashMap;
    use zbus::{OwnedObjectPath, Variant, fdo, object_server::SignalEmitter};

    type Metadata = HashMap<&'static str, Variant<'static>>;
    const PATH: &str = "/org/mpris/MediaPlayer2";
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock, mpsc};

    /// D-Bus → main thread.
    enum Command {
        Play,
        Pause,
        PlayPause,
        Stop,
        /// offset in seconds (signed)
        SeekRelative(f64),
        /// absolute position in seconds
        SeekAbsolute(f64),
    }

    /// Main thread → the `perry-mpris` server thread.
    enum Update {
        Metadata(Metadata),
        Status(&'static str),
    }

    static CMD_TX: OnceLock<Mutex<mpsc::Sender<Command>>> = OnceLock::new();
    static CMD_RX: OnceLock<Mutex<mpsc::Receiver<Command>>> = OnceLock::new();
    static UPDATE_TX: OnceLock<async_channel::Sender<Update>> = OnceLock::new();
    static INIT_FAILED: AtomicBool = AtomicBool::new(false);
    static TRACKID_COUNTER: AtomicU64 = AtomicU64::new(0);
    static LAST_STATUS: Mutex<Option<&'static str>> = Mutex::new(None);

    fn ensure_started() -> bool {
        if INIT_FAILED.load(Ordering::Relaxed) {
            return false;
        }
        if UPDATE_TX.get().is_some() {
            return true;
        }
        // Single-shot initializer — racing callers either both succeed
        // or both fail (the OnceLock writes are atomic).
        let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
        let _ = CMD_TX.set(Mutex::new(cmd_tx));
        let _ = CMD_RX.set(Mutex::new(cmd_rx));

        let (utx, urx) = async_channel::unbounded::<Update>();
        // The server thread owns urx; we share utx via OnceLock.
        if UPDATE_TX.set(utx).is_err() {
            return true; // another thread won the race
        }

        let pid = std::process::id();
        std::thread::Builder::new()
            .name("perry-mpris".into())
            .spawn(move || {
                crate::background::block_on(run_server(pid, urx));
            })
            .map(|_| true)
            .unwrap_or_else(|_| {
                INIT_FAILED.store(true, Ordering::Relaxed);
                false
            })
    }

    async fn run_server(pid: u32, urx: async_channel::Receiver<Update>) {
        if serve(pid, urx).await.is_err() {
            INIT_FAILED.store(true, Ordering::Relaxed);
        }
    }

    async fn serve(pid: u32, urx: async_channel::Receiver<Update>) -> zbus::Result<()> {
        let connection = zbus::conn::Builder::session()
            .name(format!("org.mpris.MediaPlayer2.perry-{pid}"))
            .serve_at(PATH, PerryRoot)
            .serve_at(
                PATH,
                PerryPlayer {
                    metadata: Metadata::new(),
                    status: "Stopped",
                },
            )
            .build()
            .await?;
        let iface = connection
            .object_server()
            .interface::<_, PerryPlayer>(PATH)
            .await?;
        while let Ok(update) = urx.recv().await {
            let mut player = iface.get_mut().await;
            match update {
                Update::Metadata(metadata) => {
                    player.metadata = metadata;
                    player.metadata_changed(iface.signal_emitter()).await?;
                }
                Update::Status(status) => {
                    player.status = status;
                    player
                        .playback_status_changed(iface.signal_emitter())
                        .await?;
                }
            }
        }
        Ok(())
    }

    pub fn push_now_playing(title: String, artist: String, album: String, artwork: String) {
        if !ensure_started() {
            return;
        }
        let trackid_str = format!(
            "/org/perry/track/{}",
            TRACKID_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let mut metadata = Metadata::new();
        metadata.insert("xesam:title", title.into());
        if !artist.is_empty() {
            metadata.insert("xesam:artist", vec![artist].into());
        }
        if !album.is_empty() {
            metadata.insert("xesam:album", album.into());
        }
        if !artwork.is_empty() {
            metadata.insert("mpris:artUrl", artwork.into());
        }
        if let Ok(tid) = OwnedObjectPath::try_from(trackid_str) {
            metadata.insert("mpris:trackid", tid.into());
        }
        if let Some(tx) = UPDATE_TX.get() {
            // Unbounded: `try_send` can only fail if the server thread
            // is gone, which is the same "drop it" case `send` was.
            let _ = tx.try_send(Update::Metadata(metadata));
        }
    }

    pub fn push_playback_status(state: MediaState) {
        let status = match state {
            MediaState::Playing => "Playing",
            MediaState::Paused | MediaState::Ready => "Paused",
            MediaState::Idle | MediaState::Loading | MediaState::Ended | MediaState::Error => {
                "Stopped"
            }
        };
        // Don't push if MPRIS hasn't been initialised yet — we only
        // bring up the D-Bus server on the first set_now_playing call,
        // and a state change before that means the app isn't using
        // Now Playing at all.
        if UPDATE_TX.get().is_none() {
            return;
        }
        // De-dupe identical status pushes; the GStreamer poll fires
        // every 100 ms and most ticks don't change state, but
        // derive_state() can still flip Loading↔Ready spuriously.
        let mut last = LAST_STATUS.lock().unwrap();
        if *last == Some(status) {
            return;
        }
        *last = Some(status);
        if let Some(tx) = UPDATE_TX.get() {
            let _ = tx.try_send(Update::Status(status));
        }
    }

    /// Drain any pending D-Bus commands and dispatch them to the
    /// first live player. Called from `poll_tick` on the main thread.
    pub fn drain_commands() {
        let rx = match CMD_RX.get() {
            Some(r) => r,
            None => return,
        };
        let rx = rx.lock().unwrap();
        while let Ok(cmd) = rx.try_recv() {
            let handle = match PLAYERS.with(|p| p.first_handle()) {
                Some(h) => h,
                None => continue,
            };
            match cmd {
                Command::Play => super::play(handle),
                Command::Pause => super::pause(handle),
                Command::PlayPause => PLAYERS.with(|p| p.toggle(handle)),
                Command::Stop => super::stop(handle),
                Command::SeekRelative(offset) => {
                    let cur = super::get_current_time(handle);
                    super::seek(handle, (cur + offset).max(0.0));
                }
                Command::SeekAbsolute(pos) => super::seek(handle, pos.max(0.0)),
            }
        }
    }

    fn send_cmd(cmd: Command) {
        if let Some(tx) = CMD_TX.get() {
            let _ = tx.lock().unwrap().send(cmd);
        }
    }

    struct PerryRoot;

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl PerryRoot {
        async fn raise(&self) -> fdo::Result<()> {
            Ok(())
        }
        async fn quit(&self) -> fdo::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn can_quit(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn fullscreen(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn set_fullscreen(&self, _fullscreen: bool) -> zbus::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn can_raise(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn has_track_list(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn identity(&self) -> fdo::Result<String> {
            Ok("Perry".into())
        }
        #[zbus(property)]
        async fn desktop_entry(&self) -> fdo::Result<String> {
            Ok(String::new())
        }
        #[zbus(property)]
        async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
            Ok(vec!["http".into(), "https".into(), "file".into()])
        }
        #[zbus(property)]
        async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
            Ok(vec![
                "audio/mpeg".into(),
                "audio/aac".into(),
                "audio/ogg".into(),
                "audio/flac".into(),
                "audio/wav".into(),
                "audio/x-wav".into(),
            ])
        }
    }

    struct PerryPlayer {
        metadata: Metadata,
        status: &'static str,
    }

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl PerryPlayer {
        #[zbus(signal)]
        async fn seeked(ctxt: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

        async fn next(&self) -> fdo::Result<()> {
            Ok(())
        }
        async fn previous(&self) -> fdo::Result<()> {
            Ok(())
        }
        async fn pause(&self) -> fdo::Result<()> {
            send_cmd(Command::Pause);
            Ok(())
        }
        async fn play_pause(&self) -> fdo::Result<()> {
            send_cmd(Command::PlayPause);
            Ok(())
        }
        async fn stop(&self) -> fdo::Result<()> {
            send_cmd(Command::Stop);
            Ok(())
        }
        async fn play(&self) -> fdo::Result<()> {
            send_cmd(Command::Play);
            Ok(())
        }
        async fn seek(&self, offset: i64) -> fdo::Result<()> {
            send_cmd(Command::SeekRelative(offset as f64 / 1_000_000.0));
            Ok(())
        }
        async fn set_position(&self, _track_id: OwnedObjectPath, position: i64) -> fdo::Result<()> {
            send_cmd(Command::SeekAbsolute(position as f64 / 1_000_000.0));
            Ok(())
        }
        async fn open_uri(&self, _uri: String) -> fdo::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn playback_status(&self) -> &str {
            self.status
        }
        #[zbus(property)]
        async fn loop_status(&self) -> &str {
            "None"
        }
        #[zbus(property)]
        async fn set_loop_status(&self, _loop_status: String) -> zbus::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn rate(&self) -> fdo::Result<f64> {
            Ok(1.0)
        }
        #[zbus(property)]
        async fn set_rate(&self, _rate: f64) -> zbus::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn shuffle(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn set_shuffle(&self, _shuffle: bool) -> zbus::Result<()> {
            Ok(())
        }
        #[zbus(property)]
        async fn metadata(&self) -> &Metadata {
            &self.metadata
        }
        #[zbus(property)]
        async fn volume(&self) -> fdo::Result<f64> {
            Ok(1.0)
        }
        #[zbus(property)]
        async fn set_volume(&self, _volume: f64) -> zbus::Result<()> {
            Ok(())
        }
        #[zbus(property(emits_changed_signal = "false"))]
        async fn position(&self) -> fdo::Result<i64> {
            Ok(0)
        }
        #[zbus(property)]
        async fn minimum_rate(&self) -> fdo::Result<f64> {
            Ok(1.0)
        }
        #[zbus(property)]
        async fn maximum_rate(&self) -> fdo::Result<f64> {
            Ok(1.0)
        }
        #[zbus(property)]
        async fn can_go_next(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn can_go_previous(&self) -> fdo::Result<bool> {
            Ok(false)
        }
        #[zbus(property)]
        async fn can_play(&self) -> fdo::Result<bool> {
            Ok(true)
        }
        #[zbus(property)]
        async fn can_pause(&self) -> fdo::Result<bool> {
            Ok(true)
        }
        #[zbus(property)]
        async fn can_seek(&self) -> fdo::Result<bool> {
            Ok(true)
        }
        #[zbus(property(emits_changed_signal = "false"))]
        async fn can_control(&self) -> fdo::Result<bool> {
            Ok(true)
        }
    }
}
