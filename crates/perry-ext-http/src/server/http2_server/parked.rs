//! The end of a session's and a stream's record.
//!
//! Once `'close'` was emitted the program is the only owner. The record is
//! parked: it stays readable while a JS value names it, a live stream names its
//! session, and the collector drops it after that.

use perry_ffi::{GcRootVisitor, Handle, NativeRegistrationIdentity};

use super::*;

pub(super) fn park(handle: i64) {
    perry_ffi::park_reclaimable_ffi(handle, &H2_PAYLOADS);
}

struct H2Payloads;

static H2_PAYLOADS: H2Payloads = H2Payloads;

impl perry_ffi::handle_lifecycle::ParkedPayloadOwner for H2Payloads {
    fn release(&self, identity: NativeRegistrationIdentity) {
        // Strings, vectors and closure addresses: dropping runs no JS.
        drop(perry_ffi::release_reclaimed_payload(identity));
    }

    /// What [`scan`] visits for a live record. The record of a thread that ended is another
    /// thread's to decide, and its cells went with their heap: it only names its session.
    fn edges(&self, id: Handle, out: &mut Vec<u64>) {
        fn closures<'a>(callbacks: impl Iterator<Item = &'a i64>, out: &mut Vec<u64>) {
            out.extend(
                callbacks
                    .filter(|callback| **callback > 0)
                    .map(|callback| handle_to_pointer_f64(*callback).to_bits()),
            );
        }
        out.extend(perry_ffi::native_handle_props(id));
        let agent = perry_ffi::agent_post::current_agent();
        let _ = perry_ffi::with_handle::<Http2SessionHandle, _, _>(id, |session| {
            if session.owner_agent != agent {
                return;
            }
            let pings = session.ping_sent.iter().map(|(_, callback)| callback);
            let settings = session
                .settings_sent
                .iter()
                .map(|(_, _, callback)| callback);
            closures(
                session
                    .listeners
                    .values()
                    .flatten()
                    .chain(&session.close_callbacks)
                    .chain(pings)
                    .chain(settings)
                    .chain([&session.identity_callback]),
                out,
            );
            let held = [
                session.socket_value,
                session.destroy_error,
                session.block_list,
            ];
            out.extend(held.map(f64::to_bits));
        });
        let _ = perry_ffi::with_handle::<Http2StreamHandle, _, _>(id, |stream| {
            out.push(handle_to_pointer_f64(stream.session_handle).to_bits());
            if stream.owner_agent != agent {
                return;
            }
            closures(stream.listeners.values().flatten(), out);
            out.extend(
                [
                    stream.sent_headers,
                    stream.sent_trailers,
                    stream.sent_info_headers,
                ]
                .map(f64::to_bits),
            );
            out.extend(stream.exchange.map(|exchange| exchange.error.to_bits()));
        });
    }
}

/// Visit what this agent's sessions and streams hold. Every agent visits its
/// own, and their listener lists.
pub(crate) fn scan(visitor: &mut GcRootVisitor<'_>) {
    fn listeners(lists: &mut HashMap<String, Vec<i64>>, visitor: &mut GcRootVisitor<'_>) {
        for callback in lists.values_mut().flatten() {
            visitor.visit_i64_slot(callback);
        }
    }
    let agent = perry_ffi::agent_post::current_agent();
    // Only these two kinds of scan ask for the ids a record names.
    let names_ids = visitor.is_full_mark() || visitor.is_cycle_start();
    perry_ffi::iter_handle_entries_of_mut::<Http2SessionHandle, _>(|id, session| {
        if session.owner_agent != agent {
            return;
        }
        visitor.payload(id, |visitor| {
            visitor.visit_nanbox_f64_slot(&mut session.socket_value);
            visitor.visit_nanbox_f64_slot(&mut session.destroy_error);
            visitor.visit_nanbox_f64_slot(&mut session.block_list);
            listeners(&mut session.listeners, visitor);
            for callback in session.close_callbacks.iter_mut() {
                visitor.visit_i64_slot(callback);
            }
            for (_, callback) in session.ping_sent.iter_mut() {
                visitor.visit_i64_slot(callback);
            }
            for (_, _, callback) in session.settings_sent.iter_mut() {
                visitor.visit_i64_slot(callback);
            }
            visitor.visit_i64_slot(&mut session.identity_callback);
        });
    });
    perry_ffi::iter_handle_entries_of_mut::<Http2StreamHandle, _>(|id, stream| {
        if stream.owner_agent != agent {
            return;
        }
        visitor.payload(id, |visitor| {
            listeners(&mut stream.listeners, visitor);
            visitor.visit_nanbox_f64_slot(&mut stream.sent_headers);
            visitor.visit_nanbox_f64_slot(&mut stream.sent_trailers);
            visitor.visit_nanbox_f64_slot(&mut stream.sent_info_headers);
            if let Some(exchange) = stream.exchange.as_mut() {
                visitor.visit_nanbox_f64_slot(&mut exchange.error);
            }
            // The id is not reissued while the stream has it, which only a full
            // mark decides.
            if names_ids {
                visitor.visit_nanbox_f64_slot(&mut handle_to_pointer_f64(stream.session_handle));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::handle_lifecycle::ParkedPayloadOwner;

    #[test]
    fn a_parked_session_names_every_callback_the_scanner_visits() {
        let session = register_turnloop_server_session(
            0,
            f64::from_bits(TAG_UNDEFINED),
            0,
            false,
            "h2c",
            Default::default(),
        );
        let record = perry_ffi::get_handle_mut::<Http2SessionHandle>(session).unwrap();
        record.close_callbacks.push(0x1000);
        record
            .ping_sent
            .push_back((std::time::Instant::now(), 0x2000));
        record.identity_callback = 0x3000;
        let mut edges = Vec::new();
        H2_PAYLOADS.edges(session, &mut edges);
        for callback in [0x1000, 0x2000, 0x3000] {
            assert!(edges.contains(&handle_to_pointer_f64(callback).to_bits()));
        }
        // Adopted from a thread that ended: its cells are gone.
        record.owner_agent = u64::MAX;
        edges.clear();
        H2_PAYLOADS.edges(session, &mut edges);
        // An empty property bag is the word zero.
        edges.retain(|word| *word != 0);
        assert!(edges.is_empty(), "{edges:x?}");
        record.identity_callback = 0;
        perry_ffi::drop_handle(session);
    }
}
