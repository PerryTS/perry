//! Native bindings for Node's `zlib` module — gzip, gunzip,
//! deflate, inflate. Sync + async variants.
//!
//! First binary-bytes wrapper port under #466 Phase 5 — reads input bytes from
//! strings/Buffers and returns registered runtime Buffers. Compressed payloads
//! aren't valid UTF-8, so the wrapper can't go through the standard
//! `read_string` / `alloc_string` path.
#![deny(unsafe_op_in_unsafe_fn)]

use flate2::read::{DeflateEncoder, ZlibEncoder};
use flate2::{Compression, GzBuilder};
use perry_ffi::ErrorKind;
#[cfg(test)]
use perry_ffi::{alloc_buffer, BufferHeader};
use std::io::{Error as IoError, ErrorKind as IoErrorKind, Read};

// #1843 — Transform-stream objects (`createGzip`/`createDeflate`/… with
// `.write`/`.end`/`.on`/`.pipe`) and Brotli one-shots. Split into its own
// module to keep this file under the 2000-line size gate.
mod stream;
pub use stream::*;

// Match zlib's platform byte rather than flate2's default "unknown" (255).
// All gzip entry points use this header; mtime stays deterministic at zero.
fn gzip_header() -> GzBuilder {
    let os = if cfg!(target_os = "macos") {
        19
    } else if cfg!(target_os = "windows") {
        10
    } else {
        3
    };
    GzBuilder::new().mtime(0).operating_system(os)
}

#[cfg(test)]
fn gzip_bytes(data: &[u8]) -> std::io::Result<Vec<u8>> {
    gzip_bytes_with(data, Compression::default())
}

// #2935: honor the `{ level }` option. `level` selects the zlib compression
// level (0 = none .. 9 = best), which changes the compressed output size.
fn gzip_bytes_with(data: &[u8], level: Compression) -> std::io::Result<Vec<u8>> {
    let mut encoder = gzip_header().read(data, level);
    let mut compressed = Vec::new();
    encoder.read_to_end(&mut compressed)?;
    Ok(compressed)
}

fn gunzip_bytes(data: &[u8]) -> std::io::Result<Vec<u8>> {
    stream::decode_bytes(data, stream::Codec::Gunzip)
}

fn throw_deflate_decode_error(err: IoError) -> ! {
    if stream::is_trailing_garbage(&err) {
        perry_ffi::throw_with_code(
            &err.to_string(),
            "ERR_TRAILING_JUNK_AFTER_STREAM_END",
            ErrorKind::TypeError,
        );
    }
    if stream::needs_dictionary(&err) {
        perry_ffi::throw_with_code(&err.to_string(), "Z_NEED_DICT", ErrorKind::Error);
    }
    if err.kind() == IoErrorKind::UnexpectedEof {
        perry_ffi::throw_with_code("unexpected end of file", "Z_BUF_ERROR", ErrorKind::Error);
    }
    perry_ffi::throw_with_code("incorrect header check", "Z_DATA_ERROR", ErrorKind::Error)
}

// Node's `zlib.deflateSync`/`inflateSync` use the zlib format (RFC 1950 —
// 0x78 header + adler32), NOT raw deflate. Raw deflate is `deflateRawSync`/
// `inflateRawSync`. Using ZlibEncoder/ZlibDecoder here makes the one-shots
// Node-byte-compatible and consistent with `createDeflate`/`createInflate`
// (which also use the zlib format), so a stream's output round-trips through
// `inflateSync` (#1843).
#[cfg(test)]
fn deflate_bytes(data: &[u8]) -> std::io::Result<Vec<u8>> {
    deflate_bytes_with(data, Compression::default())
}

// #2935: honor the `{ level }` option (see `gzip_bytes_with`).
fn deflate_bytes_with(data: &[u8], level: Compression) -> std::io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(data, level);
    let mut compressed = Vec::new();
    encoder.read_to_end(&mut compressed)?;
    Ok(compressed)
}

fn inflate_bytes(data: &[u8]) -> std::io::Result<Vec<u8>> {
    stream::decode_bytes(data, stream::Codec::Inflate)
}

// Raw deflate (RFC 1951 — no zlib header, no adler32 trailer), which is what
// `deflateRawSync`/`inflateRawSync` speak. Distinct from the zlib-format pair
// above; the comment there already drew the line, but the entry points were
// never added on this side (#8005).
fn deflate_raw_bytes_with(data: &[u8], level: Compression) -> std::io::Result<Vec<u8>> {
    let mut encoder = DeflateEncoder::new(data, level);
    let mut compressed = Vec::new();
    encoder.read_to_end(&mut compressed)?;
    Ok(compressed)
}

fn unzip_bytes(data: &[u8]) -> std::io::Result<Vec<u8>> {
    if data.starts_with(&[0x1f, 0x8b]) {
        gunzip_bytes(data)
    } else {
        inflate_bytes(data)
    }
}

fn crc32_bytes_with_seed(data: &[u8], seed: u32) -> u32 {
    let mut crc = seed ^ 0xffff_ffff;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                0xedb8_8320 ^ (crc >> 1)
            };
        }
    }
    crc ^ 0xffff_ffff
}

// ── sync variants ─────────────────────────────────────────────

/// `zlib.gzipSync(data, options?)`.
///
/// # Safety
///
/// `data_bits` is the raw NaN-box bit pattern of the data argument (a string or
/// Buffer/TypedArray); the pointer is recovered via `js_get_string_pointer_unified`.
/// `opts` is the raw NaN-boxed options value (or `undefined`); an out-of-range
/// `{ level }` throws `RangeError` before any compression runs (#2935).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_gzip_sync(data_bits: i64, opts: f64) -> f64 {
    unsafe {
        stream::js_zlib_validate_options(opts, 9); // gzip needs windowBits >= 9 (#3662)
        stream::js_zlib_validate_buffer_arg(data_bits); // options validate before the buffer
        let level = stream::compression_from_opts(opts);
        match stream::read_input_from_bits(data_bits).map(|d| gzip_bytes_with(&d, level)) {
            Some(Ok(out)) => stream::value_bytes(&out),
            _ => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// Compatibility entrypoint retaining the original one-argument native ABI.
///
/// # Safety
///
/// See `js_zlib_gunzip_sync_options` for the data argument contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_gunzip_sync(data_bits: i64) -> f64 {
    unsafe {
        js_zlib_gunzip_sync_options(
            data_bits,
            f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        )
    }
}

/// `zlib.gunzipSync(data, options?)`.
///
/// # Safety
///
/// `data_bits` is the raw NaN-box bit pattern of the data argument (#2935).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_gunzip_sync_options(data_bits: i64, opts: f64) -> f64 {
    unsafe {
        let roots = perry_ffi::TransientRootScope::enter();
        let data = roots.root_nanbox(f64::from_bits(data_bits as u64));
        let opts = roots.root_nanbox(opts);
        stream::js_zlib_validate_buffer_arg(data.get().to_bits() as i64); // #3662
        let policy = stream::completion_options(opts.get());
        match stream::read_input_from_bits(data.get().to_bits() as i64)
            .map(|d| stream::decode_options_bytes(&d, stream::Codec::Gunzip, None, policy))
        {
            Some(Ok(out)) => stream::value_bytes(&out),
            Some(Err(err)) => throw_deflate_decode_error(err),
            _ => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// `zlib.deflateSync(data, options?)`.
///
/// # Safety
///
/// `data_bits` is the raw NaN-box bit pattern of the data argument; `opts` is
/// the raw NaN-boxed options value. An out-of-range `{ level }` throws
/// `RangeError` before any compression runs (#2935).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_deflate_sync(data_bits: i64, opts: f64) -> f64 {
    unsafe {
        let roots = perry_ffi::TransientRootScope::enter();
        let data = roots.root_nanbox(f64::from_bits(data_bits as u64));
        let opts = roots.root_nanbox(opts);
        let (captured, dictionary) = stream::sync_options(opts.get(), 8);
        let opts = roots.root_nanbox(captured);
        stream::js_zlib_validate_buffer_arg(data.get().to_bits() as i64);
        let level = stream::compression_from_opts(opts.get());
        if stream::sync_info(opts.get()) {
            let input = stream::read_input_from_bits(data.get().to_bits() as i64).unwrap();
            return stream::sync_info_result(input, opts.get(), stream::Codec::Deflate, dictionary);
        }
        match stream::read_input_from_bits(data.get().to_bits() as i64).map(|d| {
            if let Some(dictionary) = dictionary {
                stream::deflate_dictionary_bytes(&d, level, &dictionary)
            } else {
                deflate_bytes_with(&d, level)
            }
        }) {
            Some(Ok(out)) => stream::value_bytes(&out),
            _ => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// `zlib.inflateSync(data, options?)`.
///
/// # Safety
///
/// `data_bits` is the raw NaN-box bit pattern of the data argument (#2935).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_inflate_sync(data_bits: i64, opts: f64) -> f64 {
    unsafe {
        let roots = perry_ffi::TransientRootScope::enter();
        let data = roots.root_nanbox(f64::from_bits(data_bits as u64));
        let opts = roots.root_nanbox(opts);
        let (captured, dictionary) = stream::sync_options(opts.get(), 0);
        let opts = roots.root_nanbox(captured);
        stream::js_zlib_validate_buffer_arg(data.get().to_bits() as i64);
        if stream::sync_info(opts.get()) {
            let input = stream::read_input_from_bits(data.get().to_bits() as i64).unwrap();
            return stream::sync_info_result(input, opts.get(), stream::Codec::Inflate, dictionary);
        }
        let policy = stream::completion_options(opts.get());
        match stream::read_input_from_bits(data.get().to_bits() as i64)
            .map(|d| stream::decode_options_bytes(&d, stream::Codec::Inflate, dictionary, policy))
        {
            Some(Ok(out)) => stream::value_bytes(&out),
            Some(Err(err)) => throw_deflate_decode_error(err),
            _ => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// `zlib.deflateRawSync(data, opts)` — raw deflate, no zlib wrapper.
///
/// # Safety
///
/// NOTE THE ABI: codegen declares this pair as `(DOUBLE, DOUBLE)` and
/// `(DOUBLE, DOUBLE)` (`runtime_decls/stdlib_ffi/third_party.rs`), unlike the
/// zlib-format one-shots beside it which take the data as `I64`. The parameter
/// types must match the DECLARATION, not this crate's local convention — the
/// bits are the same NaN-boxed value either way, so a mismatch would link
/// cleanly and misread the argument.
///
/// #4917: honor `options.level`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_deflate_raw_sync(data_value: f64, opts: f64) -> f64 {
    unsafe {
        stream::js_zlib_validate_options(opts, 8);
        let data_bits = data_value.to_bits() as i64;
        stream::js_zlib_validate_buffer_arg(data_bits);
        let level = stream::compression_from_opts(opts);
        match stream::read_input_from_bits(data_bits).map(|d| deflate_raw_bytes_with(&d, level)) {
            Some(Ok(out)) => stream::value_bytes(&out),
            _ => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// Compatibility entrypoint retaining the original one-argument native ABI.
///
/// # Safety
///
/// See `js_zlib_inflate_raw_sync_options` for the data argument contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_inflate_raw_sync(data_value: f64) -> f64 {
    unsafe {
        js_zlib_inflate_raw_sync_options(
            data_value,
            f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        )
    }
}

/// `zlib.inflateRawSync(data, options?)` — raw inflate, no zlib wrapper.
///
/// # Safety
///
/// See `js_zlib_deflate_raw_sync` on the `DOUBLE` ABI.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_inflate_raw_sync_options(data_value: f64, opts: f64) -> f64 {
    unsafe {
        let roots = perry_ffi::TransientRootScope::enter();
        let data = roots.root_nanbox(data_value);
        let opts = roots.root_nanbox(opts);
        stream::js_zlib_validate_buffer_arg(data.get().to_bits() as i64);
        let policy = stream::completion_options(opts.get());
        match stream::read_input_from_bits(data.get().to_bits() as i64)
            .map(|d| stream::decode_options_bytes(&d, stream::Codec::InflateRaw, None, policy))
        {
            Some(Ok(out)) => stream::value_bytes(&out),
            Some(Err(err)) => throw_deflate_decode_error(err),
            None => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// `zlib.unzipSync(data)` — auto-detect gzip or zlib-wrapped deflate input.
///
/// # Safety
///
/// `data_value` must be a valid NaN-boxed string, Buffer, or TypedArray value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_unzip_sync(data_value: f64) -> f64 {
    unsafe {
        let data_bits = data_value.to_bits() as i64;
        stream::js_zlib_validate_buffer_arg(data_bits);
        match stream::read_input_from_bits(data_bits).map(|data| unzip_bytes(&data)) {
            Some(Ok(out)) => stream::value_bytes(&out),
            Some(Err(err)) => throw_deflate_decode_error(err),
            None => f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        }
    }
}

/// `zlib.crc32(data, seed?)` using the reflected IEEE polynomial.
///
/// # Safety
///
/// Both arguments must be valid NaN-boxed JavaScript values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_crc32(data_value: f64, seed: f64) -> f64 {
    unsafe {
        unsafe extern "C" {
            fn js_zlib_validate_crc32_args(data: f64, seed: f64) -> u32;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let data = roots.root_nanbox(data_value);
        let seed = roots.root_nanbox(seed);
        // Validate before owning copied bytes: a JS throw skips Rust cleanup.
        let seed = js_zlib_validate_crc32_args(data.get(), seed.get());
        match stream::read_input_from_bits(data.get().to_bits() as i64) {
            Some(data) => f64::from(crc32_bytes_with_seed(&data, seed)),
            None => 0.0,
        }
    }
}

// `zlib.createBrotliDecompress` and the other `create*` Transform-stream
// factories now live in `stream.rs` (returning real stream handles).

// ── callback variants ─────────────────────────────────────────

/// `zlib.gzip(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_gzip(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(data_value, options, callback_value, stream::Codec::Gzip);
    }
}

/// `zlib.gunzip(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_gunzip(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(data_value, options, callback_value, stream::Codec::Gunzip);
    }
}

/// `zlib.deflate(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_deflate(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(
            data_value,
            options,
            callback_value,
            stream::Codec::Deflate,
        );
    }
}

/// `zlib.inflate(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_inflate(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(
            data_value,
            options,
            callback_value,
            stream::Codec::Inflate,
        );
    }
}

/// `zlib.deflateRaw(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_deflate_raw(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(
            data_value,
            options,
            callback_value,
            stream::Codec::DeflateRaw,
        );
    }
}

/// `zlib.inflateRaw(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_inflate_raw(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(
            data_value,
            options,
            callback_value,
            stream::Codec::InflateRaw,
        );
    }
}

/// `zlib.unzip(data, options?, callback) -> undefined`.
///
/// # Safety
/// `data_value` and `callback_value` are raw NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_zlib_unzip(data_value: f64, options: f64, callback_value: f64) {
    unsafe {
        stream::queue_one_shot_callback(data_value, options, callback_value, stream::Codec::Unzip);
    }
}

/// Run the node:zlib codec constructor `name` on an existing receiver: the
/// `super(opts)` of `class C extends Gzip` reached through a runtime parent
/// value (perry-runtime's `js_fetch_or_value_super`). The receiver keeps its
/// own prototype, so the subclass overrides stay in its chain. Returns the
/// receiver, or `undefined` when `name` is not a codec constructor.
///
/// # Safety
/// `name` must be valid for `name_len` bytes; `owner` is the subclass
/// instance and `opts` a raw NaN-boxed JS value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_zlib_subclass_init(
    name: *const u8,
    name_len: usize,
    owner: f64,
    opts: f64,
) -> f64 {
    unsafe {
        let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        if name.is_null() {
            return undefined;
        }
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, name_len)).unwrap_or("");
        let init: unsafe extern "C" fn(f64, f64) -> f64 = match name {
            "Gzip" => js_zlib_gzip_init,
            "Gunzip" => js_zlib_gunzip_init,
            "Deflate" => js_zlib_deflate_init,
            "Inflate" => js_zlib_inflate_init,
            "DeflateRaw" => js_zlib_deflate_raw_init,
            "InflateRaw" => js_zlib_inflate_raw_init,
            "Unzip" => js_zlib_unzip_init,
            "BrotliCompress" => js_zlib_brotli_compress_init,
            "BrotliDecompress" => js_zlib_brotli_decompress_init,
            "ZstdCompress" => js_zlib_zstd_compress_init,
            "ZstdDecompress" => js_zlib_zstd_decompress_init,
            _ => return undefined,
        };
        init(owner, opts)
    }
}

/// Dispatch a captured `node:zlib` export through the external zlib archive.
///
/// Optimized builds strip the bundled codecs from `perry-stdlib` and link this
/// crate instead. Direct calls still target the exported `js_zlib_*` symbols,
/// while value calls such as `util.promisify(zlib.gzip)` enter the runtime's
/// native-module dispatcher. This is the external counterpart of
/// `perry_stdlib::zlib::js_zlib_native_dispatch`, keeping both call paths on
/// the same implementation.
///
/// # Safety
/// `method` and `args` must be valid for their corresponding lengths. Every
/// argument is a raw NaN-boxed JS value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_zlib_native_dispatch(
    method: *const u8,
    method_len: usize,
    args: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        if method.is_null() || method_len == 0 {
            return undefined;
        }
        let name =
            std::str::from_utf8(std::slice::from_raw_parts(method, method_len)).unwrap_or("");
        let arg = |index: usize| -> f64 {
            if index < args_len && !args.is_null() {
                *args.add(index)
            } else {
                undefined
            }
        };

        match name {
            "gzipSync" => js_zlib_gzip_sync(arg(0).to_bits() as i64, arg(1)),
            "gunzipSync" => js_zlib_gunzip_sync_options(arg(0).to_bits() as i64, arg(1)),
            "deflateSync" => js_zlib_deflate_sync(arg(0).to_bits() as i64, arg(1)),
            "inflateSync" => js_zlib_inflate_sync(arg(0).to_bits() as i64, arg(1)),
            "deflateRawSync" => js_zlib_deflate_raw_sync(arg(0), arg(1)),
            "inflateRawSync" => js_zlib_inflate_raw_sync_options(arg(0), arg(1)),
            "unzipSync" => js_zlib_unzip_sync(arg(0)),
            "brotliCompressSync" => js_zlib_brotli_compress_sync(arg(0).to_bits() as i64, arg(1)),
            "brotliDecompressSync" => {
                js_zlib_brotli_decompress_sync(arg(0).to_bits() as i64, arg(1))
            }
            "zstdCompressSync" => js_zlib_zstd_compress_sync(arg(0), arg(1)),
            "zstdDecompressSync" => js_zlib_zstd_decompress_sync(arg(0), arg(1)),
            "crc32" => js_zlib_crc32(arg(0), if args_len >= 2 { arg(1) } else { 0.0 }),
            "gzip" => {
                js_zlib_gzip(arg(0), arg(1), arg(2));
                undefined
            }
            "gunzip" => {
                js_zlib_gunzip(arg(0), arg(1), arg(2));
                undefined
            }
            "deflate" => {
                js_zlib_deflate(arg(0), arg(1), arg(2));
                undefined
            }
            "inflate" => {
                js_zlib_inflate(arg(0), arg(1), arg(2));
                undefined
            }
            "deflateRaw" => {
                js_zlib_deflate_raw(arg(0), arg(1), arg(2));
                undefined
            }
            "inflateRaw" => {
                js_zlib_inflate_raw(arg(0), arg(1), arg(2));
                undefined
            }
            "unzip" => {
                js_zlib_unzip(arg(0), arg(1), arg(2));
                undefined
            }
            "brotliCompress" => {
                js_zlib_brotli_compress(arg(0), arg(1), arg(2));
                undefined
            }
            "brotliDecompress" => {
                js_zlib_brotli_decompress(arg(0), arg(1), arg(2));
                undefined
            }
            "zstdCompress" => {
                js_zlib_zstd_compress(arg(0), arg(1), arg(2));
                undefined
            }
            "zstdDecompress" => {
                js_zlib_zstd_decompress(arg(0), arg(1), arg(2));
                undefined
            }
            "createGzip" | "Gzip" => js_zlib_create_gzip(arg(0)),
            "createGunzip" | "Gunzip" => js_zlib_create_gunzip(arg(0)),
            "createDeflate" | "Deflate" => js_zlib_create_deflate(arg(0)),
            "createInflate" | "Inflate" => js_zlib_create_inflate(arg(0)),
            "createDeflateRaw" | "DeflateRaw" => js_zlib_create_deflate_raw(arg(0)),
            "createInflateRaw" | "InflateRaw" => js_zlib_create_inflate_raw(arg(0)),
            "createUnzip" | "Unzip" => js_zlib_create_unzip(arg(0)),
            "createBrotliCompress" | "BrotliCompress" => js_zlib_create_brotli_compress(arg(0)),
            "createBrotliDecompress" | "BrotliDecompress" => {
                js_zlib_create_brotli_decompress(arg(0))
            }
            "createZstdCompress" | "ZstdCompress" => js_zlib_create_zstd_compress(arg(0)),
            "createZstdDecompress" | "ZstdDecompress" => js_zlib_create_zstd_decompress(arg(0)),
            _ => undefined,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::{alloc_closure, read_buffer_bytes, JsValue, RawClosureHeader};
    use std::cell::Cell;

    thread_local! {
        static DISPATCH_CALLBACK_FIRED: Cell<bool> = const { Cell::new(false) };
        static DISPATCH_CALLBACK_OK: Cell<bool> = const { Cell::new(false) };
    }

    extern "C" fn record_dispatch_callback(
        _closure: *const RawClosureHeader,
        _this: perry_ffi::JsThis,
        err: f64,
        value: f64,
    ) -> f64 {
        DISPATCH_CALLBACK_FIRED.with(|fired| fired.set(true));
        let err_is_null = err.to_bits() == JsValue::NULL.bits();
        let output = JsValue::from_bits(value.to_bits()).as_pointer::<BufferHeader>();
        let output_is_gzip = perry_ffi::bytes::no_gc(|scope| {
            read_buffer_bytes(output, scope).is_some_and(|bytes| bytes.starts_with(&[0x1f, 0x8b]))
        });
        DISPATCH_CALLBACK_OK.with(|ok| ok.set(err_is_null && output_is_gzip));
        f64::from_bits(JsValue::UNDEFINED.bits())
    }

    #[test]
    fn gzip_then_gunzip_round_trips_text() {
        let input = b"hello, world! hello, world! hello, world!";
        let compressed = gzip_bytes(input).unwrap();
        // Compression should actually compress repeating text.
        assert!(compressed.len() < input.len());
        let decompressed = gunzip_bytes(&compressed).unwrap();
        assert_eq!(decompressed, input);
    }

    #[test]
    fn gzip_matches_node_bytes() {
        let input = b"hello hello hello hello hello world";
        let mut expected = vec![
            0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0xc0,
            0x41, 0x96, 0xe7, 0x17, 0xe5, 0xa4, 0, 0, 0x92, 0x80, 5, 0x89, 0x23, 0, 0, 0,
        ];
        if cfg!(target_os = "macos") {
            expected[9] = 19;
        }
        if cfg!(target_os = "windows") {
            expected[9] = 10;
        }
        let compressed = gzip_bytes(input).unwrap();
        assert_eq!(compressed, expected);
        assert_eq!(gunzip_bytes(&compressed).unwrap(), input);
    }

    #[test]
    fn gunzip_reads_all_gzip_members() {
        let a = gzip_bytes(b"first ").unwrap();
        let b = gzip_bytes(b"second ").unwrap();
        let c = gzip_bytes(b"third").unwrap();
        let mut concatenated = Vec::new();
        concatenated.extend_from_slice(&a);
        concatenated.extend_from_slice(&b);
        concatenated.extend_from_slice(&c);
        assert_eq!(gunzip_bytes(&concatenated).unwrap(), b"first second third");
    }

    #[test]
    fn gunzip_rejects_invalid_data() {
        assert!(gunzip_bytes(b"not a gzip stream").is_err());
    }

    #[test]
    fn deflate_then_inflate_round_trips() {
        let input = b"deflate test deflate test deflate test deflate test";
        let compressed = deflate_bytes(input).unwrap();
        let decompressed = inflate_bytes(&compressed).unwrap();
        assert_eq!(decompressed, input);
    }

    #[test]
    fn inflate_rejects_raw_deflate_payload() {
        use flate2::read::DeflateEncoder;

        let mut raw = Vec::new();
        DeflateEncoder::new(&b"hello"[..], Compression::default())
            .read_to_end(&mut raw)
            .unwrap();
        assert!(inflate_bytes(&raw).is_err());
    }

    #[test]
    fn unzip_auto_detects_gzip_and_zlib_streams() {
        let input = b"hello from unzip";
        assert_eq!(unzip_bytes(&gzip_bytes(input).unwrap()).unwrap(), input);
        assert_eq!(unzip_bytes(&deflate_bytes(input).unwrap()).unwrap(), input);
    }

    #[test]
    fn crc32_matches_node_with_optional_seed() {
        assert_eq!(crc32_bytes_with_seed(b"hello", 0), 907_060_870);
        assert_eq!(crc32_bytes_with_seed(b"hello", 123), 3_088_217_944);
        assert_eq!(crc32_bytes_with_seed(b"", 0), 0);
    }

    // A one-shot has a write completion and a separately queued final flush.
    // Drain the real event-loop phases; one check phase cannot settle both.
    fn pump_dispatch_callbacks() {
        for _ in 0..1024 {
            let micro = perry_runtime::promise::js_promise_run_microtasks();
            let immediate = perry_runtime::timer::js_event_loop_check_phase();
            if micro == 0 && immediate == 0 {
                return;
            }
        }
        panic!("zlib dispatch did not become idle");
    }

    #[test]
    fn external_native_dispatch_routes_async_gzip_callback() {
        let _agent = crate::stream::OwnAgent::enter();
        DISPATCH_CALLBACK_FIRED.with(|fired| fired.set(false));
        DISPATCH_CALLBACK_OK.with(|ok| ok.set(false));

        let scope = perry_ffi::TransientRootScope::enter();
        let callback = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(alloc_closure(
                perry_ffi::js_function_info!(record_dispatch_callback, 2; with_declared(2)),
                0,
            ))
            .bits(),
        ));

        let input = alloc_buffer(b"captured zlib export");
        assert!(!input.is_null());
        let args = [
            f64::from_bits(JsValue::from_object_ptr(input).bits()),
            callback.get(),
        ];
        let method = b"gzip";
        let result = unsafe {
            js_ext_zlib_native_dispatch(method.as_ptr(), method.len(), args.as_ptr(), args.len())
        };

        assert_eq!(result.to_bits(), JsValue::UNDEFINED.bits());
        pump_dispatch_callbacks();
        assert!(DISPATCH_CALLBACK_FIRED.with(Cell::get));
        assert!(DISPATCH_CALLBACK_OK.with(Cell::get));
    }

    #[test]
    fn external_dispatch_accepts_options_and_honors_level_zero() {
        let _agent = crate::stream::OwnAgent::enter();
        extern "C" fn callback(
            _closure: *const RawClosureHeader,
            _this: perry_ffi::JsThis,
            err: f64,
            output: f64,
        ) -> f64 {
            assert_eq!(err.to_bits(), JsValue::NULL.bits());
            let bytes = perry_ffi::bytes::no_gc(|scope| {
                read_buffer_bytes(
                    JsValue::from_bits(output.to_bits()).as_pointer::<BufferHeader>(),
                    scope,
                )
                .unwrap()
                .to_vec()
            });
            // The repeated input compresses to far less than 4096 bytes at the
            // default level, so this fails if dispatch silently drops options.
            assert!(bytes.len() > 4096);
            assert_eq!(gunzip_bytes(&bytes).unwrap(), vec![b'A'; 4096]);
            DISPATCH_CALLBACK_FIRED.with(|fired| fired.set(true));
            f64::from_bits(JsValue::UNDEFINED.bits())
        }
        DISPATCH_CALLBACK_FIRED.with(|fired| fired.set(false));
        let scope = perry_ffi::TransientRootScope::enter();
        let callback = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(alloc_closure(
                perry_ffi::js_function_info!(callback, 2; with_declared(2)),
                0,
            ))
            .bits(),
        ));
        let data = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(alloc_buffer(&vec![b'A'; 4096])).bits(),
        ));
        let options = perry_ffi::alloc_null_proto_object(&[("level", JsValue::from_number(0.0))]);
        let args = [data.get(), f64::from_bits(options.bits()), callback.get()];
        unsafe {
            js_ext_zlib_native_dispatch(b"gzip".as_ptr(), 4, args.as_ptr(), args.len());
            pump_dispatch_callbacks();
        }
        assert!(DISPATCH_CALLBACK_FIRED.with(Cell::get));
    }

    static PLAIN_THREAD_CALLBACKS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    extern "C" fn count_plain_thread_callback(
        _closure: *const RawClosureHeader,
        _this: perry_ffi::JsThis,
        _err: f64,
        _value: f64,
    ) -> f64 {
        PLAIN_THREAD_CALLBACKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        f64::from_bits(JsValue::UNDEFINED.bits())
    }

    /// Queue a one-shot gzip on the calling thread; optionally run its check
    /// phase. Both threads below act for the primary agent from their own
    /// arenas, as any thread that is not a worker does.
    fn queue_plain_thread_one_shot(run: bool) {
        // This plain thread retains PRIMARY_AGENT, but still needs the static
        // shape seed that emitted main and enter_worker_agent normally run.
        perry_ffi::initialize_runtime_fixture();
        let scope = perry_ffi::TransientRootScope::enter();
        let callback = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(alloc_closure(
                perry_ffi::js_function_info!(count_plain_thread_callback, 2; with_declared(2)),
                0,
            ))
            .bits(),
        ));
        let data = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(alloc_buffer(b"plain thread")).bits(),
        ));
        let args = [data.get(), callback.get()];
        unsafe {
            js_ext_zlib_native_dispatch(b"gzip".as_ptr(), 4, args.as_ptr(), args.len());
        }
        if run {
            pump_dispatch_callbacks();
        }
    }

    /// A thread's exit frees its arena, and the next thread's arena may reuse
    /// those addresses. An immediate the exited thread left queued must go
    /// with it: run later it called a dead closure, or a TypeError on whatever
    /// object the next thread allocated there.
    #[test]
    fn plain_thread_exit_drops_its_queued_one_shots() {
        PLAIN_THREAD_CALLBACKS.store(0, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(|| queue_plain_thread_one_shot(false))
            .join()
            .unwrap();
        std::thread::spawn(|| queue_plain_thread_one_shot(true))
            .join()
            .unwrap();
        assert_eq!(
            PLAIN_THREAD_CALLBACKS.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "only the live thread's callback runs"
        );
    }

    /// Codegen links all four entry points of every family by name, so a
    /// missing export is an undefined symbol in user programs; naming each
    /// one here turns that into a build failure of this test.
    #[test]
    fn exports_the_full_binding_abi_for_every_family() {
        let _abi: [*const (); 44] = [
            js_zlib_gzip_sync as *const (),
            js_zlib_gzip as *const (),
            js_zlib_create_gzip as *const (),
            js_zlib_gzip_init as *const (),
            js_zlib_gunzip_sync as *const (),
            js_zlib_gunzip as *const (),
            js_zlib_create_gunzip as *const (),
            js_zlib_gunzip_init as *const (),
            js_zlib_deflate_sync as *const (),
            js_zlib_deflate as *const (),
            js_zlib_create_deflate as *const (),
            js_zlib_deflate_init as *const (),
            js_zlib_inflate_sync as *const (),
            js_zlib_inflate as *const (),
            js_zlib_create_inflate as *const (),
            js_zlib_inflate_init as *const (),
            js_zlib_deflate_raw_sync as *const (),
            js_zlib_deflate_raw as *const (),
            js_zlib_create_deflate_raw as *const (),
            js_zlib_deflate_raw_init as *const (),
            js_zlib_inflate_raw_sync as *const (),
            js_zlib_inflate_raw as *const (),
            js_zlib_create_inflate_raw as *const (),
            js_zlib_inflate_raw_init as *const (),
            js_zlib_unzip_sync as *const (),
            js_zlib_unzip as *const (),
            js_zlib_create_unzip as *const (),
            js_zlib_unzip_init as *const (),
            js_zlib_brotli_compress_sync as *const (),
            js_zlib_brotli_compress as *const (),
            js_zlib_create_brotli_compress as *const (),
            js_zlib_brotli_compress_init as *const (),
            js_zlib_brotli_decompress_sync as *const (),
            js_zlib_brotli_decompress as *const (),
            js_zlib_create_brotli_decompress as *const (),
            js_zlib_brotli_decompress_init as *const (),
            js_zlib_zstd_compress_sync as *const (),
            js_zlib_zstd_compress as *const (),
            js_zlib_create_zstd_compress as *const (),
            js_zlib_zstd_compress_init as *const (),
            js_zlib_zstd_decompress_sync as *const (),
            js_zlib_zstd_decompress as *const (),
            js_zlib_create_zstd_decompress as *const (),
            js_zlib_zstd_decompress_init as *const (),
        ];
    }
}

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        perry_ffi::initialize_runtime_fixture();
        let roots = perry_ffi::TransientRootScope::enter();
        let record = roots.root_addr(unsafe {
            perry_ffi::runtime_layouts::alloc_runtime_record(
                perry_ffi::runtime_layouts::RECORD_PCHECKED031::desc(),
            )
        } as i64);
        let pointer = record.get() as *const perry_ffi::ObjectHeader;
        assert!(!pointer.is_null());
        unsafe {
            assert_eq!((*pointer).class_id, 0);
            assert_ne!(
                (*pointer).parent_class_id & 0x8000_0000,
                0,
                "the empty handle placeholder must carry a registered layout"
            );
            assert!(perry_ffi::ObjectHeader::meta_is_null(pointer));
        }
    }
}
