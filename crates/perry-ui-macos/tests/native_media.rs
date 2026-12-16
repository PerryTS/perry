//! `perry/media` on a real `AVPlayer`, with a silent sound.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos as _;
    use std::time::{Duration, Instant};

    #[link(name = "AVFoundation", kind = "framework")]
    #[link(name = "CoreMedia", kind = "framework")]
    unsafe extern "C" {
        safe fn perry_media_create_player(url: i64) -> i64;
        safe fn perry_media_destroy(handle: f64);
        safe fn perry_media_play(handle: f64);
        safe fn perry_media_stop(handle: f64);
        safe fn perry_media_set_rate(handle: f64, rate: f64);
        safe fn perry_media_set_volume(handle: f64, volume: f64);
        safe fn perry_media_get_current_time(handle: f64) -> f64;
        safe fn perry_media_get_duration(handle: f64) -> f64;
        safe fn perry_media_get_state(handle: f64) -> i64;
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_media: test");
        return;
    }
    let turn = || unsafe {
        let run_loop: Retained<AnyObject> = msg_send![objc2::class!(NSRunLoop), mainRunLoop];
        let until: Retained<AnyObject> =
            msg_send![objc2::class!(NSDate), dateWithTimeIntervalSinceNow: 0.05f64];
        let _: () = msg_send![&*run_loop, runUntilDate: &*until];
    };
    let state = |player: f64| unsafe {
        perry_ffi::copy_string_from_raw(perry_media_get_state(player) as *const u8)
    };
    let wait_for = |player: f64, wanted: &str| {
        let start = Instant::now();
        while state(player) != wanted {
            let waited = start.elapsed();
            assert!(
                waited < Duration::from_secs(20),
                "{} is not {wanted}",
                state(player)
            );
            turn();
        }
    };

    let seconds = 1;
    let path = std::env::temp_dir().join(format!("perry-native-media-{}.wav", std::process::id()));
    std::fs::write(&path, silence(seconds)).unwrap();
    let url = perry_ffi::alloc_string(&format!("file://{}", path.display())).as_raw() as i64;

    let player = perry_media_create_player(url) as f64;
    assert!(player > 0.0);
    perry_media_set_volume(player, 0.0);
    wait_for(player, "ready");
    perry_media_set_rate(player, 0.5);
    for _ in 0..6 {
        turn();
    }
    assert_eq!(state(player), "ready", "a speed does not start the player");
    perry_media_set_rate(player, 1.0);

    perry_media_play(player);
    wait_for(player, "playing");
    assert_eq!(perry_media_get_duration(player), seconds as f64);
    wait_for(player, "ended");
    perry_media_play(player);
    wait_for(player, "playing");
    perry_media_stop(player);
    wait_for(player, "ready");
    assert_eq!(perry_media_get_current_time(player), 0.0);
    perry_media_destroy(player);
    assert_eq!(state(player), "idle");

    let early = perry_media_create_player(url) as f64;
    perry_media_set_volume(early, 0.0);
    perry_media_play(early);
    wait_for(early, "ended");
    perry_media_destroy(early);
    std::fs::remove_file(path).unwrap();
    println!("native_media: PASS");
}

/// A WAV file of 16-bit mono samples.
#[cfg(target_os = "macos")]
fn silence(seconds: u32) -> Vec<u8> {
    const RATE: u32 = 44_100;
    let length = RATE * 2 * seconds;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + length).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend([1u16, 1].map(u16::to_le_bytes).concat());
    file.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    file.extend([2u16, 16].map(u16::to_le_bytes).concat());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.resize(file.len() + length as usize, 0);
    file
}

#[cfg(not(target_os = "macos"))]
fn main() {}
