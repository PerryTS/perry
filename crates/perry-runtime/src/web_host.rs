//! Requests from a `--target web-runtime` program to the page running it.
//!
//! The channel is one descriptor that only `perry-host.js` serves, everything
//! in a browser, the time zone and CPU under Node: write a request, read the
//! reply.
//! It adds no import, so the same archive still links a plain WASI module; every
//! other host answers `EBADF` and [`call`] returns `None`.
//!
//! Strings and byte arrays travel as a little-endian `u32` length and the bytes.

/// Outside any descriptor a WASI host hands out. `perry-host.js` names it too.
const FD: i32 = 0x7065_7272;

pub const TIME_ZONE_OFFSET: u8 = 1;
pub const STORAGE_LOAD: u8 = 2;
pub const STORAGE_SET: u8 = 3;
pub const STORAGE_REMOVE: u8 = 4;
pub const STORAGE_CLEAR: u8 = 5;
pub const FETCH_START: u8 = 6;
pub const FETCH_ABORT: u8 = 7;
pub const FETCH_POLL: u8 = 8;
pub const OPEN_URL: u8 = 9;
pub const DARK_MODE: u8 = 10;
pub const DEVICE_IDIOM: u8 = 11;
pub const HAPTIC: u8 = 12;
pub const SHARE_URL: u8 = 13;
pub const NOTIFY: u8 = 14;
pub const LOCALE: u8 = 15;
pub const DEVICE_MODEL: u8 = 16;
pub const AUDIO: u8 = 17;
pub const AUDIO_DATA: u8 = 18;
pub const TIME_ZONE_NAME: u8 = 19;
pub const HOST_ARCH: u8 = 20;

pub fn call(op: u8, payload: &[u8]) -> Option<Vec<u8>> {
    let mut request = Vec::with_capacity(payload.len() + 1);
    request.push(op);
    request.extend_from_slice(payload);
    // SAFETY: `request` and `chunk` are live buffers of the lengths passed.
    unsafe {
        if libc::write(FD, request.as_ptr().cast(), request.len()) < 0 {
            return None;
        }
        let mut reply = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = libc::read(FD, chunk.as_mut_ptr().cast(), chunk.len());
            if n <= 0 {
                return Some(reply);
            }
            reply.extend_from_slice(&chunk[..n as usize]);
        }
    }
}

pub fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

pub fn take<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (len, rest) = input.split_first_chunk::<4>()?;
    let (bytes, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    *input = rest;
    Some(bytes)
}

pub fn take_string(input: &mut &[u8]) -> Option<String> {
    take(input).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}
