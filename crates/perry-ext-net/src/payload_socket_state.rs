//! The JS state of a socket: the fields it is born with, and as it opens.

use super::payload_transport::{self as p, SOCKET};
use super::{payload_provider as provider, payload_socket as socket};
use perry_ffi::native_payload as np;
use perry_ffi::{JsValue, TransientRootScope};

/// What a socket has not got when it opens.
const UNSET: &[&str] = &[
    "closeError",
    provider::WRITE,
    "server",
    "serverGroup",
    "parser",
    "encrypted",
    "authorized",
    "servername",
    "alpnProtocol",
    "authorizationError",
    "protocol",
    "peerCertificateDer",
    "sentIssuersDer",
    "trustedIssuersDer",
    "trustsDefaultRoots",
    "chainAuthorized",
    "ownCertificateDer",
    "checkServerIdentity",
    "identityHost",
    "identityAccepted",
    "identityRefused",
    "sessionReused",
    "tlsConnected",
    "cipher",
    "tlsWrapper",
    "tlsParent",
    super::payload_lookup::CONNECTION,
    super::payload_lookup::ERRORS,
];

static STATE: p::RecordShape = p::RecordShape::new(&[
    UNSET,
    &[
        "destroyed",
        "hadError",
        "unconnectedWriteFailed",
        "bytesRead",
        "bytesWritten",
        socket::LastFlow::KEY,
        "refed",
        "callbacks",
        provider::TCP,
        provider::CONNECT,
        provider::SHUTDOWN,
        "codecOwner",
        "localAddress",
        "localPort",
        "localFamily",
        "peerAddress",
        "peerPort",
        "peerFamily",
    ],
]);

/// The state of the new socket `owner`.
pub(crate) fn open_new_state(owner: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let own = socket::link(owner.get());
    // SAFETY: The owner/link is family-checked on this agent; the record is rooted.
    unsafe {
        if JsValue::from_bits(p::socket_state(own, false).to_bits()).is_undefined() {
            let record = scope.root_nanbox(STATE.birth());
            open_state(record.get(), true);
            if np::link_born_state(own, &SOCKET, record.get()) {
                return record.get();
            }
        }
    }
    let state = scope.root_nanbox(socket::state(owner.get()));
    open_state(state.get(), false);
    state.get()
}

/// The fields of a socket's state as they are when it opens. In a state that is
/// `new` the undefined ones are so from their birth.
pub(crate) fn open_state(state: f64, new: bool) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(state);
    for key in ["destroyed", "hadError", "unconnectedWriteFailed"] {
        p::record_set(state.get(), key, f64::from_bits(JsValue::FALSE.bits()));
    }
    for key in ["bytesRead", "bytesWritten", socket::LastFlow::KEY] {
        p::record_set(state.get(), key, 0.0);
    }
    if !new {
        for key in UNSET {
            p::record_set(state.get(), key, p::undefined());
        }
    }
    p::record_set(state.get(), "refed", f64::from_bits(JsValue::TRUE.bits()));
    // SAFETY: This allocation runs on the owning agent; its array result is installed into a rooted
    // record before further allocation.
    let callbacks = unsafe { perry_ffi::js_array_alloc(0) };
    p::record_set(state.get(), "callbacks", p::boxed_addr(callbacks as i64));
}
