//! Callback helpers use the existing codec driver for a write followed by a
//! separately queued empty final flush. Both completions belong to one ZLIB.
use super::*;

unsafe extern "C" {
    fn js_async_hooks_provider_init(name: *const u8, len: usize) -> u64;
    fn js_async_hooks_provider_defer_destroy(id: u64, turns: u32);
    fn js_async_hooks_provider_run_catching_deferred_destroy(
        id: u64,
        turns: u32,
        callback: unsafe extern "C" fn(*mut c_void) -> f64,
        data: *mut c_void,
    ) -> f64;
    fn js_async_hooks_provider_run_catching_deferred_destroy_on_error(
        id: u64,
        turns: u32,
        callback: unsafe extern "C" fn(*mut c_void) -> f64,
        data: *mut c_void,
    ) -> f64;
}

// Only Rust-owned output crosses the two completions. The working codec
// belongs exclusively to the real public engine in owner.engine.
// The private ordinary owner is a traced closure capture, not a JS address in
// native state. No constructor/prototype is installed for this attached cell.
struct Completion {
    output: Vec<u8>,
}
/// The input as it was at the call, which a later transfer or detach of its
/// buffer does not change. The first job takes it out of its capture slot,
/// outside the trap that a throw of its hooks lands in.
enum Input {
    Held(bytes::Pinned),
    Copied(Vec<u8>),
}
impl Input {
    unsafe fn of(data: f64) -> Self {
        match bytes::pin(JsValue::from_bits(data.to_bits())) {
            Some(held) => Self::Held(held),
            None => Self::Copied(
                unsafe { read_input_from_bits(data.to_bits() as i64) }.unwrap_or_default(),
            ),
        }
    }
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Held(held) if held.is_empty() => &[],
            Self::Held(held) => unsafe { std::slice::from_raw_parts(held.as_ptr(), held.len()) },
            Self::Copied(copy) => copy,
        }
    }
}
/// Output bytes.
impl perry_ffi::native_stream::Payload for Completion {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Leaf;
}
static COMPLETION_VTABLE: ns::PayloadVTable = ns::payload_vtable::<Completion>(None);
static COMPLETION: np::PayloadFamily =
    np::PayloadFamily::new::<Completion>(0, "ZlibCompletion", false, &COMPLETION_VTABLE);

pub(crate) unsafe fn queue_one_shot_callback(data: f64, options: f64, callback: f64, codec: Codec) {
    unsafe {
        let roots = TransientRootScope::enter();
        let data = roots.root_nanbox(data);
        let (options, callback) = if js_zlib_is_callback(options) != 0 {
            (f64::from_bits(UNDEFINED), options)
        } else {
            (options, callback)
        };
        let options = roots.root_nanbox(options);
        let callback = roots.root_nanbox(callback);
        if matches!(codec, Codec::Gzip | Codec::Deflate | Codec::DeflateRaw) {
            js_zlib_validate_options(
                options.get(),
                if matches!(codec, Codec::Gzip) { 9 } else { 8 },
            );
        }
        js_zlib_validate_callback(callback.get());
        js_zlib_validate_buffer_arg(data.get().to_bits() as i64);
        let (max_output_length, large_window) = if matches!(codec, Codec::BrotliDecompress) {
            (
                js_zlib_brotli_max_output_length(options.get()),
                js_zlib_brotli_large_window(options.get()) != 0,
            )
        } else {
            (0, false)
        };
        let owner = roots.root_nanbox(f64::from_bits(
            perry_ffi::alloc_null_proto_object(&[]).bits(),
        ));
        // Read with the other options at call time; the job only consults the owner.
        if large_window {
            np::own(owner.get(), "brotliLargeWindow", 1.0);
        }
        let id = js_async_hooks_provider_init(b"ZLIB".as_ptr(), 4);
        let input = Box::into_raw(Box::new(Input::of(data.get())));
        queue_job(&[
            input as usize as f64,
            options.get(),
            callback.get(),
            codec as u32 as f64,
            id as f64,
            owner.get(),
            0.0,
            max_output_length as f64,
        ]);
    }
}

unsafe fn queue_job(values: &[f64; 8]) {
    unsafe {
        let roots = TransientRootScope::enter();
        let values: Vec<_> = values.iter().map(|v| roots.root_nanbox(*v)).collect();
        let job = roots.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(job, 0),
                8,
            ))
            .bits(),
        ));
        for (index, value) in values.iter().enumerate() {
            let value = value.get();
            #[cfg(test)]
            let value = if index == 2 && sabotage("raw_one_shot_callback") {
                JsValue::from_bits(value.to_bits()).as_pointer::<RawClosureHeader>() as usize as f64
            } else {
                value
            };
            perry_ffi::set_closure_capture_f64(
                JsValue::from_bits(job.get().to_bits()).as_pointer(),
                index as u32,
                value,
            );
        }
        assert!(ns::queue_immediate(job.get()));
    }
}

struct Call {
    input: Option<Box<Input>>,
    options: perry_ffi::TransientRootedNanbox,
    callback: perry_ffi::TransientRootedNanbox,
    owner: perry_ffi::TransientRootedNanbox,
    codec: u32,
    final_phase: bool,
    max_output_length: usize,
}
extern "C" fn job(c: *const RawClosureHeader, _: JsThis) -> f64 {
    let roots = TransientRootScope::enter();
    unsafe {
        let input = perry_ffi::closure_capture_f64(c, 0) as usize as *mut Input;
        let options = roots.root_nanbox(perry_ffi::closure_capture_f64(c, 1));
        let callback = perry_ffi::closure_capture_f64(c, 2);
        #[cfg(test)]
        let callback = if sabotage("raw_one_shot_callback") {
            f64::from_bits(
                JsValue::from_object_ptr(callback as usize as *mut RawClosureHeader).bits(),
            )
        } else {
            callback
        };
        let callback = roots.root_nanbox(callback);
        let codec = perry_ffi::closure_capture_f64(c, 3) as u32;
        let id = perry_ffi::closure_capture_f64(c, 4) as u64;
        let owner = roots.root_nanbox(perry_ffi::closure_capture_f64(c, 5));
        let final_phase = perry_ffi::closure_capture_f64(c, 6) != 0.0;
        let mut call = Call {
            input: (!input.is_null()).then(|| Box::from_raw(input)),
            options,
            callback,
            owner,
            codec,
            final_phase,
            max_output_length: perry_ffi::closure_capture_f64(c, 7) as usize,
        };
        let result = if final_phase {
            js_async_hooks_provider_run_catching_deferred_destroy(
                id,
                4,
                run,
                std::ptr::from_mut(&mut call).cast(),
            )
        } else {
            // A throw runs no destructors: the input is freed here, then the throw goes on.
            let result = perry_ffi::catch_throw(|| {
                js_async_hooks_provider_run_catching_deferred_destroy_on_error(
                    id,
                    4,
                    run,
                    std::ptr::from_mut(&mut call).cast(),
                )
            })
            .map_err(|error| roots.root_nanbox(error));
            drop(call.input.take());
            result.unwrap_or_else(|error| perry_ffi::throw_program_value(error.get()))
        };
        // Queue only after the first scope restored successfully. A throwing
        // hook cannot leave a queued completion that calls the user later.
        if !final_phase {
            if result == 1.0 {
                queue_job(&[
                    0.0,
                    f64::from_bits(UNDEFINED),
                    call.callback.get(),
                    codec as f64,
                    id as f64,
                    call.owner.get(),
                    1.0,
                    call.max_output_length as f64,
                ]);
            } else {
                js_async_hooks_provider_defer_destroy(id, 4);
            }
        }
    }
    f64::from_bits(UNDEFINED)
}

unsafe extern "C" fn run(context: *mut c_void) -> f64 {
    unsafe {
        let call = &*(context as *const Call);
        let roots = TransientRootScope::enter();
        let input = call.input.as_deref().map_or(&[][..], Input::as_slice);
        if !call.final_phase {
            assert!(np::attach(
                call.owner.get(),
                &COMPLETION,
                Completion { output: Vec::new() },
                std::mem::size_of::<Completion>(),
            ));
            let (codec, family) = match call.codec {
                0 => (Codec::Gzip, &GZIP),
                1 => (Codec::Gunzip, &GUNZIP),
                2 => (Codec::Deflate, &DEFLATE),
                3 => (Codec::Inflate, &INFLATE),
                4 => (Codec::DeflateRaw, &DEFLATE_RAW),
                5 => (Codec::InflateRaw, &INFLATE_RAW),
                6 => (Codec::Unzip, &UNZIP),
                7 => (Codec::BrotliCompress, &BROTLI_COMPRESS),
                8 => (Codec::BrotliDecompress, &BROTLI_DECOMPRESS),
                9 => (Codec::ZstdCompress, &ZSTD_COMPRESS),
                10 => (Codec::ZstdDecompress, &ZSTD_DECOMPRESS),
                _ => unreachable!("private one-shot codec capture"),
            };
            let level = if matches!(codec, Codec::Gzip | Codec::Deflate | Codec::DeflateRaw) {
                compression_from_opts(call.options.get())
            } else {
                Compression::default()
            };
            // The original callback path resolved only level. Do not re-read its
            // getters or start applying previously ignored options in the factory.
            let snapshot = roots.root_nanbox(f64::from_bits(
                perry_ffi::alloc_null_proto_object(&[]).bits(),
            ));
            np::own(snapshot.get(), "level", level.level() as f64);
            let engine = roots.root_nanbox(create_stream(codec, family, snapshot.get(), None));
            if field(call.owner.get(), "brotliLargeWindow") == 1.0 {
                payload(engine.get()).unwrap().allow_brotli_large_window();
            }
            if matches!(codec, Codec::ZstdCompress) {
                let size = input.len();
                if let Err(error) = payload(engine.get())
                    .unwrap()
                    .pledge_zstd_source_size(size as u64)
                {
                    throw_zstd_error(&error);
                }
            }
            // Both jobs capture the ordinary owner; this field is traced/re-written.
            // No JS address is hidden in Completion, and no second driver exists.
            np::own(call.owner.get(), "engine", engine.get());
        }
        let engine = roots.root_nanbox(field(call.owner.get(), "engine"));
        let mut consumed = 0;
        let (error, output_limit_exceeded) = loop {
            let (status, error, codec_bytes, completion_bytes, output_limit_exceeded) = {
                // No native borrow survives accounting, property writes or JS.
                let state = np::get_mut::<Completion>(call.owner.get(), &COMPLETION).unwrap();
                let codec = payload(engine.get()).unwrap();
                let mut out = ns::StepOut {
                    consumed: 0,
                    out: std::ptr::null(),
                    out_len: 0,
                    status: ns::StepStatus::NEED_INPUT,
                    code: 0,
                    external_bytes: 0,
                };
                codec.step(
                    &ns::StepIn {
                        op: if call.final_phase {
                            ns::StreamOp::FINAL
                        } else {
                            ns::StreamOp::WRITE
                        },
                        flush_kind: 0,
                        input: input.as_ptr().add(consumed),
                        len: input.len() - consumed,
                    },
                    &mut out,
                );
                consumed += out.consumed.min(input.len() - consumed);
                // The codec scratch is fixed-size; never append an oversized result.
                let output_limit_exceeded = call.codec == Codec::BrotliDecompress as u32
                    && out.out_len > call.max_output_length.saturating_sub(state.output.len());
                if !output_limit_exceeded && out.out_len > 0 {
                    state
                        .output
                        .extend_from_slice(std::slice::from_raw_parts(out.out, out.out_len));
                }
                let error = if out.status == ns::StepStatus::ERROR {
                    let (message, name, errno) = codec.error_details(out.code);
                    // Brotli decoder failures carry the decoder's own code, as the
                    // stream form does; zlib codecs keep the message-derived code.
                    let brotli = (call.codec == Codec::BrotliDecompress as u32
                        && name.starts_with("ERR__"))
                    .then_some((name, errno));
                    Some((message, out.code == 5, brotli))
                } else {
                    None
                };
                (
                    out.status,
                    error,
                    codec.external_bytes(),
                    std::mem::size_of::<Completion>() + state.output.capacity(),
                    output_limit_exceeded,
                )
            };
            np::set_external_bytes(engine.get(), &CODEC_VTABLE, codec_bytes);
            np::set_external_bytes(call.owner.get(), &COMPLETION_VTABLE, completion_bytes);
            if output_limit_exceeded || error.is_some() || status != ns::StepStatus::MORE {
                break (error, output_limit_exceeded);
            }
        };
        progress(engine.get());
        if !output_limit_exceeded && error.is_none() && !call.final_phase {
            return 1.0;
        }
        // The same public engine did the work. Its codec is closed once before
        // allocating the result or invoking possibly reentrant/throwing user code.
        release(engine.get());
        let err = roots.root_nanbox(if output_limit_exceeded {
            f64::from_bits(
                perry_ffi::error_value_with_code(
                    &format!(
                        "Cannot create a Buffer larger than {} bytes",
                        call.max_output_length
                    ),
                    "ERR_BUFFER_TOO_LARGE",
                    ErrorKind::RangeError,
                )
                .bits(),
            )
        } else if let Some((message, truncated, brotli)) = error {
            let err = roots.root_nanbox(js_zlib_stream_error(
                message.as_ptr(),
                message.len(),
                i32::from(truncated),
            ));
            drop(message);
            if let Some((name, errno)) = brotli {
                let name = roots.root_nanbox(f64::from_bits(
                    JsValue::from_string_ptr(alloc_string(&name).as_raw()).bits(),
                ));
                error_field(err.get(), "code", name.get());
                error_field(err.get(), "errno", errno as f64);
            }
            err.get()
        } else {
            f64::from_bits(JsValue::NULL.bits())
        });
        let value = roots.root_nanbox(if err.get().to_bits() == JsValue::NULL.bits() {
            let (ptr, len) = {
                let state = np::get_mut::<Completion>(call.owner.get(), &COMPLETION).unwrap();
                (state.output.as_ptr(), state.output.len())
            };
            // Rust storage stays attached to the rooted owner during allocation.
            // No native reference crosses it; the factory copies these stable bytes.
            value_bytes(std::slice::from_raw_parts(ptr, len))
        } else {
            f64::from_bits(UNDEFINED)
        });
        // Close drops output capacity too, even when user code throws past Rust Drop.
        np::close(call.owner.get(), &COMPLETION);
        if err.get().to_bits() == JsValue::NULL.bits() {
            perry_ffi::call_value(
                call.callback.get(),
                JsThis::from_f64(engine.get()),
                &[err.get(), value.get()],
            );
        } else {
            perry_ffi::call_value(
                call.callback.get(),
                JsThis::from_f64(engine.get()),
                &[err.get()],
            );
        }
        0.0
    }
}
