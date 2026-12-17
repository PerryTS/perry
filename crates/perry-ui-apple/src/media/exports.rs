//! The player and the recorder a program calls. `sounds.rs` exports `perry_audio_*` itself.

perry_ui::export_media_playback!(crate::media::player);
perry_ui::export_audio!(crate::media::recorder);
