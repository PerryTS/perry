//! `perry/media`, `perry/audio` and the microphone half of `perry/system`.

mod exports;
mod now_playing;
mod player;
mod recorder;
mod sounds;

/// Visit the callbacks held by live players.
pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    player::scan_gc_roots(visitor);
}
