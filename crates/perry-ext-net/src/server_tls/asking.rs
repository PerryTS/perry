//! `SNICallback` and `ALPNCallback` of a server: rustls picks a certificate and
//! a protocol while it reads the ClientHello and cannot wait for the program, so
//! the hello is read ahead and the handshake starts once the program answered.

use std::collections::VecDeque;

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
    questions: VecDeque<Question>,
    asks_name: bool,
    asks_protocol: bool,
    /// Whether the handshake is one of TLS 1.3, once the hello was read.
    tls13: bool,
    owes_name: bool,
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

#[derive(Debug, PartialEq, Eq)]
pub enum Question {
    /// For `SNICallback`.
    Name(String),
    /// For `ALPNCallback`: the name, if the client sent one, and its protocols.
    Protocol(Option<String>, Vec<Vec<u8>>),
}

/// What to do after some more bytes of the client, or after an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nothing yet: the hello is incomplete, or the answer is missing.
    Wait,
    /// Ask the program, then go on with [`Asking::proceed`].
    Ask(Question),
    /// Nothing left to ask: hand these bytes to the session.
    Start(Vec<u8>),
}

impl Asking {
    pub fn of(tls: &ServerTls) -> Option<Box<Self>> {
        tls.asks().then(|| {
            Box::new(Self {
                hello: Some(Hello::default()),
                sent: Vec::new(),
                questions: VecDeque::new(),
                asks_name: tls.asks_name,
                asks_protocol: tls.asks_protocol,
                tls13: tls.default.read().unwrap().tls13,
                owes_name: false,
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
            Err(()) => return self.proceed(),
        }
        // A session that gets a hello nobody was asked about fails as well.
        if let Some(accepted) = accept(&self.sent) {
            self.ask(&accepted);
        }
        self.proceed()
    }

    fn ask(&mut self, hello: &rustls::server::Accepted) {
        let hello = hello.client_hello();
        // rustls gives the name in lower case.
        let name = hello.server_name().map(|name| {
            perry_tls_session::sent_server_name(&self.sent).unwrap_or_else(|| name.to_owned())
        });
        self.tls13 &= perry_tls_session::sent_tls13(&self.sent);
        let protocols = hello.alpn().filter(|_| self.asks_protocol);
        let protocols = protocols.map(|offered| offered.map(<[u8]>::to_vec).collect());
        self.questions
            .extend(protocols.map(|offered| Question::Protocol(name.clone(), offered)));
        if let Some(name) = name.filter(|_| self.asks_name) {
            let name = Question::Name(name);
            // The order of OpenSSL.
            if self.tls13 {
                self.questions.push_back(name);
            } else {
                self.questions.push_front(name);
            }
        }
    }

    /// What follows the hello or an answer.
    pub fn proceed(&mut self) -> Asked {
        self.hello = None;
        let question = self.questions.pop_front();
        self.owes_name = matches!(question, Some(Question::Name(_)));
        match question {
            Some(question) => Asked::Ask(question),
            None => Asked::Start(std::mem::take(&mut self.sent)),
        }
    }

    /// `ALPNCallback` refused the client: nobody else is asked about it.
    pub fn refused(&mut self) {
        self.questions.clear();
    }

    pub fn tls13(&self) -> bool {
        self.tls13
    }

    /// Whether `SNICallback` was asked and did not answer yet.
    pub fn owes_name(&self) -> bool {
        self.owes_name
    }

    pub fn retained_bytes(&self) -> usize {
        let hello = self.hello.as_ref().map_or(0, |it| it.message.capacity());
        size_of::<Self>() + hello + self.sent.capacity()
    }
}

impl Accepted {
    /// What is known of a client whose hello was read, before a callback or the
    /// handshake.
    pub fn asked(&self, name: Option<&str>, asking: &Asking) {
        if let Some(name) = name {
            let _ = self.requested_name.set(name.to_owned());
        }
        let _ = self.tls13.set(asking.tls13());
    }

    /// What this connection handshakes with, once the callbacks answered.
    pub fn config(self: &Arc<Self>) -> Arc<ServerConfig> {
        let mut config = (*self.default.config).clone();
        if let Some(protocol) = self.protocol.get() {
            config.alpn_protocols = vec![protocol.clone()];
        }
        let server = &self.server;
        if server.asks_name && server.request_cert && config.ticketer.enabled() {
            config.ticketer = self.clone();
        }
        config.cert_resolver = self.clone();
        Arc::new(config)
    }

    /// What `ALPNCallback` answered; `None` refuses the client, about which then
    /// nobody else is asked.
    pub fn answer_protocol(&self, protocol: Option<Vec<u8>>) {
        if protocol.is_none() {
            self.answer(None);
        }
        // No client offers an empty name, so that one fails the handshake.
        let _ = self.protocol.set(protocol.unwrap_or_default());
    }

    /// `socket.setKeyCert(context)` in a callback: what this connection serves.
    /// Who judges the client stays the same.
    pub fn set_key_cert(&self, options: ServerOptions) -> Result<(), OptionError> {
        let context = self.server.context(ServerOptions {
            version_mask: 0,
            ..options
        })?;
        *self.key_cert.lock().unwrap() = context.selected_by_name().map(Arc::new);
        Ok(())
    }

    /// What `SNICallback` answered for this connection; `None` leaves the
    /// server's own context in charge.
    pub fn answer(&self, chosen: Option<Selected>) {
        let chosen = chosen.and_then(|it| it.0);
        if chosen.is_some() {
            // The later choice counts, as in Node.
            *self.key_cert.lock().unwrap() = None;
        }
        let _ = self.answer.set(chosen);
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
        self.asks_name || self.asks_protocol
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

/// What `closure`, the function an `SNICallback` answers with, was called with:
/// the context it chose. Its second capture tells whether it was called before.
/// `waits` gives the server while the client still waits for the answer. Err is
/// the error that ends the client, `None` where it does not wait.
///
/// # Safety
/// `closure` has two captures, and all are live JS values.
pub unsafe fn name_answer(
    closure: *const perry_ffi::RawClosureHeader,
    error: f64,
    context: f64,
    waits: impl Fn() -> Option<Arc<ServerTls>>,
) -> Result<Option<Selected>, Option<f64>> {
    // SAFETY: the caller's contract; the context is read before anything else
    // allocates.
    unsafe {
        let again = is_truthy(perry_ffi::closure_capture_f64(closure, 1));
        let yes = f64::from_bits(perry_ffi::JsValue::TRUE.bits());
        perry_ffi::set_closure_capture_f64(closure.cast_mut(), 1, yes);
        if again {
            return Err(Some(answered_twice()));
        }
        let server = waits().ok_or(None)?;
        if is_truthy(error) {
            return Err(Some(error));
        }
        let read = server.read_answer(context);
        // A getter of the context can have ended the connection.
        waits().ok_or(None)?;
        read.map_err(|(code, message)| {
            let scope = perry_ffi::TransientRootScope::enter();
            let error = scope.root_nanbox(crate::payload_socket::error(code, &message));
            if code.is_empty() {
                let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
                crate::payload_transport::own_set(error.get(), "code", undefined);
            }
            Some(error.get())
        })
    }
}

/// Node's error for a program that answers twice.
fn answered_twice() -> f64 {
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

/// Calls the `ALPNCallback` of a server, as Node with the socket as `this`. The
/// answer is one of the `offered` protocols, or `None` to refuse them all. Err
/// is what the callback threw, undefined for a falsy value, or Node's error for
/// another answer.
///
/// # Safety
/// `callback` is a live closure and `socket` a live JS value.
pub unsafe fn ask_protocol(
    callback: f64,
    socket: f64,
    servername: Option<&str>,
    offered: &[Vec<u8>],
) -> Result<Option<Vec<u8>>, f64> {
    use crate::payload_transport::{boxed_addr, own_set};
    unsafe extern "C-unwind" {
        fn js_closure_unbox_callee_checked_rebind(callee: f64, receiver: f64) -> i64;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let [callback, socket] = [callback, socket].map(|it| scope.root_nanbox(it));
    // Node reads the names as ASCII, without the highest bit.
    let ascii = |name: &Vec<u8>| {
        name.iter()
            .map(|it| char::from(it & 0x7f))
            .collect::<String>()
    };
    let names: Vec<_> = offered.iter().map(ascii).collect();
    let mut protocols = scope.root_addr(unsafe { perry_ffi::js_array_alloc(0) } as i64);
    for name in &names {
        let name = crate::payload_events::string(name);
        let array = protocols.get() as *mut perry_ffi::ArrayHeader;
        // SAFETY: both were read after the last allocation.
        let longer = unsafe {
            perry_ffi::js_array_push(array, perry_ffi::JsValue::from_bits(name.to_bits()))
        };
        protocols = scope.root_addr(longer as i64);
    }
    let argument = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    let servername = servername.map_or(
        f64::from_bits(perry_ffi::JsValue::FALSE.bits()),
        crate::payload_events::string,
    );
    own_set(argument.get(), "servername", servername);
    own_set(argument.get(), "protocols", boxed_addr(protocols.get()));
    let selected = perry_ffi::catch_throw(|| unsafe {
        let callee = js_closure_unbox_callee_checked_rebind(callback.get(), socket.get());
        perry_ffi::JsClosure::from_raw(callee as *const perry_ffi::RawClosureHeader)
            .call1(perry_ffi::JsThis::from_f64(socket.get()), argument.get())
    })
    .map_err(refusal)?;
    let value = perry_ffi::JsValue::from_bits(selected.to_bits());
    if value.is_undefined() {
        return Ok(None);
    }
    let selected = scope.root_nanbox(selected);
    let text = value
        .is_any_string()
        .then(|| unsafe { crate::jsvalue_to_owned_string(selected.get()) })
        .flatten();
    if let Some(at) = text.and_then(|text| names.iter().position(|it| *it == text)) {
        return Ok(Some(offered[at].clone()));
    }
    perry_ffi::catch_throw(|| {
        let text = crate::payload_lookup::display(selected.get());
        perry_ffi::throw_with_code(
            &format!(
                "ALPN callback returned a value ({text}) that did not match any of the client's offered protocols ({})",
                names.join(", ")
            ),
            "ERR_TLS_ALPN_CALLBACK_INVALID_RESULT",
            perry_ffi::ErrorKind::TypeError,
        )
    })
    .map(|_: f64| None)
    .map_err(refusal)
}
