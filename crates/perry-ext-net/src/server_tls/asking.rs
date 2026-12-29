//! `SNICallback` of a server: rustls picks a certificate while it reads the
//! ClientHello and cannot wait for one, so the hello is read ahead and the
//! handshake starts once the program answered.

use rustls::server::Acceptor;

use super::*;

/// What is kept of a client that does not wait for the answer. The rest is lost,
/// so its handshake fails; it never starts without the answer.
const LIMIT: usize = 1024 * 1024;

/// A connection whose handshake has not started. Only a server with a callback
/// makes one.
pub struct Asking {
    /// `None` once the hello was read.
    hello: Option<Hello>,
    sent: Vec<u8>,
}

/// The ClientHello that comes in, in as many records as the client likes.
#[derive(Default)]
struct Hello {
    message: Vec<u8>,
    /// How much of what was sent is in `message`.
    read: usize,
}

/// The most that one record holds.
const RECORD: usize = 1 << 14;
/// The longest hello that rustls reads.
const LONGEST: usize = 0xffff;

impl Hello {
    /// Whether the hello is complete; Err for bytes that are none.
    fn read(&mut self, sent: &[u8]) -> Result<bool, ()> {
        loop {
            if let Some(&[kind, high, middle, low]) = self.message.first_chunk() {
                let len = u32::from_be_bytes([0, high, middle, low]) as usize;
                if kind != 1 || len > LONGEST {
                    return Err(());
                }
                if self.message.len() >= 4 + len {
                    return Ok(true);
                }
            }
            let Some((&[kind, major, _, high, low], rest)) = sent[self.read..].split_first_chunk()
            else {
                return Ok(false);
            };
            let len = usize::from(u16::from_be_bytes([high, low]));
            if kind != 22 || major != 3 || !(1..=RECORD).contains(&len) {
                return Err(());
            }
            let Some(part) = rest.get(..len) else {
                return Ok(false);
            };
            self.message.extend_from_slice(part);
            self.read += 5 + len;
        }
    }

    /// The hello in full records: rustls limits the bytes of an unfinished one
    /// with the headers of its records.
    fn records(&self) -> Vec<u8> {
        let mut records = Vec::with_capacity(self.message.len() + 5 * 5);
        for part in self.message.chunks(RECORD) {
            records.extend([22, 3, 1]);
            records.extend((part.len() as u16).to_be_bytes());
            records.extend_from_slice(part);
        }
        records
    }
}

fn accept(mut records: &[u8]) -> Option<rustls::server::Accepted> {
    let mut acceptor = Acceptor::default();
    while !records.is_empty() {
        acceptor
            .read_tls(&mut records)
            .ok()
            .filter(|len| *len > 0)?;
        if let Some(accepted) = acceptor.accept().ok()? {
            return Some(accepted);
        }
    }
    None
}

/// What to do after some more bytes of the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nothing yet: the hello is incomplete, or the answer is missing.
    Wait,
    /// Ask `SNICallback` about this name, then take [`Asking::sent`].
    Name(String),
    /// Nothing to ask: hand these bytes to the session.
    Start(Vec<u8>),
}

impl Asking {
    pub fn of(tls: &ServerTls) -> Option<Box<Self>> {
        tls.asks().then(|| {
            Box::new(Self {
                hello: Some(Hello::default()),
                sent: Vec::new(),
            })
        })
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Asked {
        let Some(hello) = &mut self.hello else {
            let room = LIMIT.saturating_sub(self.sent.len());
            self.sent.extend_from_slice(&bytes[..bytes.len().min(room)]);
            return Asked::Wait;
        };
        self.sent.extend_from_slice(bytes);
        match hello.read(&self.sent) {
            Ok(false) => return Asked::Wait,
            Ok(true) => {
                self.sent.splice(..hello.read, hello.records());
            }
            // The session tells what is wrong with it.
            Err(()) => return self.start(),
        }
        // A session that gets a name nobody was asked about fails as well.
        let name = accept(&self.sent).and_then(|accepted| {
            let hello = accepted.client_hello();
            hello.server_name().map(str::to_owned)
        });
        self.hello = None;
        name.map_or_else(|| self.start(), Asked::Name)
    }

    /// The bytes the session has to start with.
    pub fn sent(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.sent)
    }

    pub fn retained_bytes(&self) -> usize {
        let hello = self.hello.as_ref().map_or(0, |it| it.message.capacity());
        size_of::<Self>() + hello + self.sent.capacity()
    }

    fn start(&mut self) -> Asked {
        self.hello = None;
        Asked::Start(self.sent())
    }
}

impl Accepted {
    /// `SNICallback` was asked about `name`.
    pub fn asked(&self, name: &str) {
        let _ = self.requested_name.set(name.to_owned());
    }

    /// What `SNICallback` answered for this connection; `None` leaves the
    /// server's own context in charge.
    pub fn answer(&self, chosen: Option<Selected>) {
        let _ = self.answer.set(chosen.and_then(|it| it.0));
    }

    pub fn server(&self) -> Arc<ServerTls> {
        self.server.clone()
    }
}

/// A context for the clients of one server that a name selects. Its versions do
/// not count, and without a certificate nothing of it does.
#[derive(Clone, Debug)]
pub struct Selected(Option<Arc<Context>>);

/// How many contexts of its program a server keeps built.
const KEPT: usize = 256;

impl ServerTls {
    /// Whether the program has to be asked about a client.
    pub fn asks(&self) -> bool {
        self.asks_name
    }

    /// The context a program gave to the callback of `SNICallback`. Err has
    /// Node's text for a value that is none. What a getter of it throws goes to
    /// the caller of the program's code.
    ///
    /// # Safety
    /// `answer` is a live JS value.
    pub unsafe fn read_answer(
        self: Arc<Self>,
        answer: f64,
    ) -> Result<Option<Selected>, OptionError> {
        // SAFETY: the caller's contract.
        let read = perry_ffi::catch_throw(|| unsafe { self.read_live_answer(answer) });
        // A throw skips the frames below it.
        drop(self);
        read.unwrap_or_else(|thrown| perry_ffi::throw_program_value(thrown))
    }

    unsafe fn read_live_answer(&self, answer: f64) -> Result<Option<Selected>, OptionError> {
        // SAFETY: the caller's contract; the context stays rooted.
        unsafe {
            let object = perry_ffi::JsValue::from_bits(answer.to_bits()).is_pointer();
            if !is_truthy(answer) || !object || js_is_symbol(answer) != 0 {
                return Ok(None);
            }
            let scope = perry_ffi::TransientRootScope::enter();
            let context = scope.root_nanbox(js_tls_native_context(answer));
            if perry_ffi::JsValue::from_bits(context.get().to_bits()).is_undefined() {
                return Err(("", "Invalid SNI context".into()));
            }
            let id = perry_ffi::runtime_get(context.get(), b"contextId").to_bits();
            self.selected(id, || ServerOptions::of_context(context.get()))
                .map(Some)
        }
    }

    /// The context `id`, built once: nothing changes one that was made.
    pub(super) fn selected(
        &self,
        id: u64,
        read: impl FnOnce() -> ServerOptions,
    ) -> Result<Selected, OptionError> {
        let kept = |(of, kept): &(u64, Selected)| (*of == id).then(|| kept.clone());
        if let Some(kept) = self.selected.lock().unwrap().iter().find_map(kept) {
            return Ok(kept);
        }
        // Without the lock: reading runs JS and can throw.
        let context = self.context(ServerOptions {
            version_mask: 0,
            ..read()
        })?;
        let context = Selected(context.selected_by_name().map(Arc::new));
        let mut kept = self.selected.lock().unwrap();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.push((id, context.clone()));
        Ok(context)
    }
}

fn refusal(thrown: f64) -> f64 {
    // SAFETY: a value that was just thrown is live.
    if unsafe { is_truthy(thrown) } {
        thrown
    } else {
        f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits())
    }
}

/// Node's error for a program that answers twice.
pub fn answered_twice() -> f64 {
    let error = perry_ffi::error_value_with_code(
        "Callback called multiple times",
        "ERR_MULTIPLE_CALLBACK",
        perry_ffi::ErrorKind::Error,
    );
    f64::from_bits(error.bits())
}

/// Calls the `SNICallback` of a server, as Node with the socket as `this`.
/// `answer` is the function that it calls back. Err is what it threw, undefined
/// for a falsy value, which is no error in Node.
///
/// # Safety
/// `callback` is a live closure, `socket` and `answer` are live JS values.
pub unsafe fn ask_name(callback: f64, socket: f64, name: &str, answer: f64) -> Result<(), f64> {
    unsafe extern "C-unwind" {
        fn js_closure_unbox_callee_checked_rebind(callee: f64, receiver: f64) -> i64;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let [callback, socket, answer] = [callback, socket, answer].map(|it| scope.root_nanbox(it));
    let name = scope.root_nanbox(crate::payload_events::string(name));
    let call = || unsafe {
        let callee = js_closure_unbox_callee_checked_rebind(callback.get(), socket.get());
        perry_ffi::JsClosure::from_raw(callee as *const perry_ffi::RawClosureHeader).call2(
            perry_ffi::JsThis::from_f64(socket.get()),
            name.get(),
            answer.get(),
        )
    };
    perry_ffi::catch_throw(call).map(drop).map_err(refusal)
}
