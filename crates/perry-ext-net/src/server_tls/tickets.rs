//! The session tickets of a server, which `getTicketKeys` and `setTicketKeys`
//! share with other processes.

use std::fmt;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::server::ProducesTickets;

use super::{from_hex, throw_received, ServerTls};
use perry_ffi::{ErrorKind, JsValue};

const NAME_LEN: usize = 16;

/// The 48 bytes of Node, of which the first 16 name the key in a ticket.
struct Keys {
    bytes: [u8; 48],
    cipher: LessSafeKey,
}

impl Keys {
    fn new(bytes: [u8; 48]) -> Self {
        let material = digest(&SHA256, &bytes);
        let key = UnboundKey::new(&aead::CHACHA20_POLY1305, material.as_ref())
            .expect("a SHA-256 digest is as long as the key");
        Self {
            bytes,
            cipher: LessSafeKey::new(key),
        }
    }

    fn name(&self) -> &[u8] {
        &self.bytes[..NAME_LEN]
    }
}

pub(super) struct Tickets {
    keys: RwLock<Keys>,
    lifetime_secs: u32,
}

impl fmt::Debug for Tickets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Tickets").finish_non_exhaustive()
    }
}

fn now_secs() -> Option<u64> {
    let age = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(age.as_secs())
}

impl Tickets {
    /// Without `keys` it makes random ones, as Node does.
    pub(super) fn new(
        keys: Option<[u8; 48]>,
        lifetime_secs: u32,
    ) -> Result<Self, ring::error::Unspecified> {
        let keys = match keys {
            Some(keys) => keys,
            None => {
                let mut keys = [0; 48];
                SystemRandom::new().fill(&mut keys)?;
                keys
            }
        };
        Ok(Self {
            keys: RwLock::new(Keys::new(keys)),
            lifetime_secs,
        })
    }

    pub(super) fn keys(&self) -> [u8; 48] {
        self.keys.read().unwrap().bytes
    }

    /// The tickets of the old keys no longer resume a session.
    pub(super) fn set_keys(&self, keys: [u8; 48]) {
        *self.keys.write().unwrap() = Keys::new(keys);
    }

    fn encrypt_at(&self, plain: &[u8], issued_at: u64) -> Option<Vec<u8>> {
        let keys = self.keys.read().ok()?;
        let mut nonce_bytes = [0_u8; aead::NONCE_LEN];
        SystemRandom::new().fill(&mut nonce_bytes).ok()?;
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let mut sealed = Vec::with_capacity(8 + plain.len() + aead::MAX_TAG_LEN);
        sealed.extend_from_slice(&issued_at.to_be_bytes());
        sealed.extend_from_slice(plain);
        keys.cipher
            .seal_in_place_append_tag(nonce, Aad::from(keys.name()), &mut sealed)
            .ok()?;
        Some([keys.name(), &nonce_bytes, &sealed].concat())
    }

    fn decrypt_at(&self, ticket: &[u8], now: u64) -> Option<Vec<u8>> {
        let keys = self.keys.read().ok()?;
        let sealed = ticket.strip_prefix(keys.name())?;
        let (nonce, sealed) = sealed.split_first_chunk::<{ aead::NONCE_LEN }>()?;
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let mut sealed = sealed.to_vec();
        let plain = keys
            .cipher
            .open_in_place(nonce, Aad::from(keys.name()), &mut sealed)
            .ok()?;
        let (issued_at, plain) = plain.split_first_chunk::<8>()?;
        let age = now.checked_sub(u64::from_be_bytes(*issued_at))?;
        (age <= u64::from(self.lifetime_secs)).then(|| plain.to_vec())
    }
}

impl ProducesTickets for Tickets {
    fn enabled(&self) -> bool {
        true
    }

    fn lifetime(&self) -> u32 {
        self.lifetime_secs
    }

    fn encrypt(&self, plain: &[u8]) -> Option<Vec<u8>> {
        self.encrypt_at(plain, now_secs()?)
    }

    fn decrypt(&self, ticket: &[u8]) -> Option<Vec<u8>> {
        self.decrypt_at(ticket, now_secs()?)
    }
}

/// The methods of `tls.Server` for a program. They throw what Node throws.
impl ServerTls {
    pub fn ticket_keys(&self) -> [u8; 48] {
        self.tickets().keys()
    }

    /// `server.getTicketKeys()`, a new Buffer.
    pub fn ticket_keys_value(&self) -> f64 {
        let keys = perry_ffi::alloc_buffer(&self.ticket_keys());
        f64::from_bits(JsValue::from_object_ptr(keys.cast::<u8>()).bits())
    }

    /// `server.setTicketKeys(keys)`.
    pub fn set_ticket_keys_value(&self, keys: f64) {
        let keys = JsValue::from_bits(keys.to_bits());
        unsafe extern "C" {
            fn js_util_types_is_array_buffer_view(value: f64) -> f64;
        }
        // SAFETY: it takes any live JS value.
        let view = unsafe { js_util_types_is_array_buffer_view(f64::from_bits(keys.bits())) };
        let is_view = view.to_bits() == JsValue::TRUE.bits();
        self.set_ticket_bytes(&bytes_of(keys).filter(|_| is_view).unwrap_or_else(|| {
            throw_received(
                "The \"buffer\" argument must be an instance of Buffer, TypedArray, or DataView.",
                f64::from_bits(keys.bits()),
            )
        }));
    }

    fn set_ticket_bytes(&self, bytes: &[u8]) {
        let Ok(keys) = bytes.try_into() else {
            perry_ffi::throw_with_code(
                "Session ticket keys must be a 48-byte buffer\n\
                 This is caused by either a bug in Node.js or incorrect usage of Node.js internals.\n\
                 Please open an issue with this stack trace at https://github.com/nodejs/node/issues\n",
                "ERR_INTERNAL_ASSERTION",
                ErrorKind::Error,
            );
        };
        self.tickets().set_keys(keys);
    }

    /// `server._getServerData()`, what a cluster sends to its workers.
    pub fn server_data_value(&self) -> f64 {
        let keys = self.ticket_keys();
        let keys: String = keys.iter().map(|byte| format!("{byte:02x}")).collect();
        let scope = perry_ffi::TransientRootScope::enter();
        let data = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        let keys = perry_ffi::alloc_string(&keys).as_raw();
        let keys = f64::from_bits(JsValue::from_string_ptr(keys).bits());
        // SAFETY: `data` is rooted, and `keys` is not used after this.
        unsafe { perry_ffi::runtime_set(data.get(), b"ticketKeys", keys) };
        data.get()
    }

    /// `server._setServerData(data)`.
    ///
    /// # Safety
    /// `data` is a live JS value.
    pub unsafe fn set_server_data_value(&self, data: f64) {
        // SAFETY: the value is read before the next allocation.
        let keys = unsafe { perry_ffi::runtime_get(data, b"ticketKeys") };
        let value = JsValue::from_bits(keys.to_bits());
        let bytes = if value.is_any_string() {
            let text = unsafe { crate::jsvalue_to_owned_string(keys) };
            text.map(|text| from_hex(text.as_bytes()))
        } else {
            bytes_of(value)
        };
        self.set_ticket_bytes(&bytes.unwrap_or_else(|| {
            throw_received(
                "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object.",
                keys,
            )
        }));
    }
}

fn bytes_of(value: JsValue) -> Option<Vec<u8>> {
    perry_ffi::bytes::no_gc(|scope| {
        let bytes = perry_ffi::value_byte_slice(value, scope);
        bytes.map(<[u8]>::to_vec)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_keys_invalidate_the_tickets_of_the_old_ones() {
        let tickets = Tickets::new(Some([0x11; 48]), 300).unwrap();
        let old = tickets.encrypt(b"session").unwrap();
        assert_eq!(tickets.decrypt(&old).as_deref(), Some(&b"session"[..]));

        // Another process with the same keys reads the ticket.
        let other = Tickets::new(Some([0x11; 48]), 300).unwrap();
        assert_eq!(other.decrypt(&old).as_deref(), Some(&b"session"[..]));

        tickets.set_keys([0x22; 48]);
        assert_eq!(tickets.keys(), [0x22; 48]);
        assert!(tickets.decrypt(&old).is_none());
        let random = [(); 2].map(|()| Tickets::new(None, 300).unwrap().keys());
        assert_ne!(random[0], random[1]);
    }

    #[test]
    fn a_ticket_expires_after_the_session_timeout() {
        let tickets = Tickets::new(Some([0x33; 48]), 300).unwrap();
        let ticket = tickets.encrypt_at(b"session", 1_000).unwrap();
        assert!(tickets.decrypt_at(&ticket, 1_300).is_some());
        assert!(tickets.decrypt_at(&ticket, 1_301).is_none());
        assert!(tickets.decrypt_at(&ticket, 999).is_none());
        assert!(tickets.decrypt_at(&ticket[..20], 1_000).is_none());
    }
}
