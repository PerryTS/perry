//! The microphone (`perry/system` audio*): an AVAudioEngine input tap that
//! feeds `perry_ui::capture`.

use crate::ws_log;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::RefCell;

/// The engine's input node has one bus. `AVAudioNodeBus` is an `NSUInteger`.
const INPUT_BUS: usize = 0;

thread_local! {
    static ENGINE: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Watch programs play sounds while the microphone is open.
#[cfg(target_os = "watchos")]
const SESSION_CATEGORY: &str = "AVAudioSessionCategoryPlayAndRecord";
#[cfg(not(any(target_os = "macos", target_os = "watchos")))]
const SESSION_CATEGORY: &str = "AVAudioSessionCategoryRecord";

/// Configure and activate the audio session and check the microphone
/// permission. Returns whether capture may start; while the permission prompt
/// is showing it may not, and the caller retries.
#[cfg(not(target_os = "macos"))]
unsafe fn prepare_session() -> bool {
    let Some(session_cls) = AnyClass::get(c"AVAudioSession") else {
        ws_log!("[audio] AVAudioSession not found");
        return false;
    };
    let session: *mut AnyObject = msg_send![session_cls, sharedInstance];
    if session.is_null() {
        ws_log!("[audio] sharedInstance is null");
        return false;
    }

    // Measurement mode turns off the voice processing (automatic gain, noise
    // reduction) that would make every level reading meaningless.
    let category = objc2_foundation::NSString::from_str(SESSION_CATEGORY);
    let mode = objc2_foundation::NSString::from_str("AVAudioSessionModeMeasurement");
    let options: usize = 0;
    let mut error: *mut AnyObject = std::ptr::null_mut();
    let category_set: bool = msg_send![
        session,
        setCategory: &*category,
        mode: &*mode,
        options: options,
        error: &mut error,
    ];
    if !category_set {
        ws_log!("[audio] failed to set audio session category/mode");
        // A watch can refuse the category and still capture.
        if !cfg!(target_os = "watchos") {
            return false;
        }
    }
    error = std::ptr::null_mut();
    let _: bool = msg_send![session, setActive: true, error: &mut error];

    // The permission is a four-character code, not 0, 1 or 2.
    const GRANTED: usize = 0x6772_6E74; // 'grnt'
    const DENIED: usize = 0x6465_6E79; // 'deny'

    let permission: usize;
    if let Some(app_cls) = AnyClass::get(c"AVAudioApplication") {
        let app: *mut AnyObject = msg_send![app_cls, sharedInstance];
        permission = msg_send![app, recordPermission];
        if permission != GRANTED && permission != DENIED {
            let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
            let _: () = msg_send![app_cls, requestRecordPermissionWithCompletionHandler: &*block];
        }
    } else if cfg!(target_os = "tvos") {
        // tvOS has no recording before AVAudioApplication, and its
        // AVAudioSession lacks the selectors used below.
        return false;
    } else {
        permission = msg_send![session, recordPermission];
        if permission != GRANTED && permission != DENIED {
            let block = block2::RcBlock::new(|_granted: objc2::runtime::Bool| {});
            let _: () = msg_send![session, requestRecordPermission: &*block];
        }
    }
    match permission {
        GRANTED => true,
        DENIED => {
            ws_log!("[audio] microphone permission denied");
            false
        }
        _ => {
            ws_log!("[audio] requesting microphone permission");
            false
        }
    }
}

pub fn start() -> i64 {
    let already_running = ENGINE.with(|e| e.borrow().is_some());
    if already_running {
        return 1;
    }
    perry_ui::capture::reset();

    unsafe {
        #[cfg(not(target_os = "macos"))]
        if !prepare_session() {
            return 0;
        }

        // Create AVAudioEngine
        let engine_cls = match AnyClass::get(c"AVAudioEngine") {
            Some(cls) => cls,
            None => {
                ws_log!("[audio] AVAudioEngine not found");
                return 0;
            }
        };
        let engine: Retained<AnyObject> = msg_send![engine_cls, new];

        // Get input node
        let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
        if input_node.is_null() {
            ws_log!("[audio] inputNode is null");
            return 0;
        }

        // Get format
        let format: *mut AnyObject = msg_send![input_node, outputFormatForBus: INPUT_BUS];
        if format.is_null() {
            ws_log!("[audio] could not get input format");
            return 0;
        }

        let sample_rate: f64 = msg_send![format, sampleRate];
        // Installing a tap with a 0 Hz format raises an Objective-C exception.
        if sample_rate <= 0.0 {
            ws_log!("[audio] no input device");
            return 0;
        }
        ws_log!("[audio] input format: {}Hz", sample_rate);

        // Create tap block
        let tap_block =
            block2::RcBlock::new(move |buffer: *mut AnyObject, _when: *mut AnyObject| {
                process_audio_buffer(buffer, sample_rate);
            });

        // Install tap
        let buffer_size: u32 = 1024;
        let _: () = msg_send![
            input_node,
            installTapOnBus: INPUT_BUS,
            bufferSize: buffer_size,
            format: format,
            block: &*tap_block,
        ];

        // Start engine
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let started: bool = msg_send![&*engine, startAndReturnError: &mut error];
        if !started {
            ws_log!("[audio] failed to start engine: {}", describe(error));
            let _: () = msg_send![input_node, removeTapOnBus: INPUT_BUS];
            return 0;
        }

        ws_log!("[audio] engine started successfully");
        ENGINE.with(|e| {
            *e.borrow_mut() = Some(engine);
        });
        1
    }
}

unsafe fn describe(error: *mut AnyObject) -> String {
    if error.is_null() {
        return "no error object".to_string();
    }
    let text: Option<Retained<objc2_foundation::NSString>> = msg_send![error, localizedDescription];
    text.map_or_else(String::new, |text| text.to_string())
}

pub fn stop() {
    ENGINE.with(|e| {
        if let Some(engine) = e.borrow_mut().take() {
            unsafe {
                let input_node: *mut AnyObject = msg_send![&*engine, inputNode];
                if !input_node.is_null() {
                    let _: () = msg_send![input_node, removeTapOnBus: INPUT_BUS];
                }
                let _: () = msg_send![&*engine, stop];
            }
            ws_log!("[audio] engine stopped");
        }
    });
}

unsafe fn process_audio_buffer(buffer: *mut AnyObject, sample_rate: f64) {
    if buffer.is_null() {
        return;
    }

    let float_channel_data: *const *const f32 = msg_send![buffer, floatChannelData];
    if float_channel_data.is_null() {
        return;
    }

    let frame_length: u32 = msg_send![buffer, frameLength];
    if frame_length == 0 {
        return;
    }

    let samples: *const f32 = *float_channel_data;
    if samples.is_null() {
        return;
    }

    let samples = std::slice::from_raw_parts(samples, frame_length as usize);
    perry_ui::capture::process(samples, sample_rate);
}
