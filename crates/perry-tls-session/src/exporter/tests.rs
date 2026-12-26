//! Each value is compared with the one of rustls's buffered connection, which
//! exports by itself, at the other end of the same handshake.

use super::*;
use crate::session::tests::{client_config, localhost, server_config, server_config_with};
use crate::TlsSession;
use rustls::{ClientConnection, ProtocolVersion, ServerConnection};

const LABEL: &[u8] = b"EXPORTER-perry";
const CONTEXTS: [Option<&[u8]>; 3] = [None, Some(b""), Some(b"some context")];

fn limited(version: ProtocolVersion) -> (Arc<rustls::ServerConfig>, Arc<rustls::ClientConfig>) {
    let mut server = server_config(&[]);
    if version == ProtocolVersion::TLSv1_2 {
        // A provider without TLS 1.3 suites has no TLS 1.3.
        let mut provider = rustls::crypto::ring::default_provider();
        provider
            .cipher_suites
            .retain(|suite| suite.tls13().is_none());
        server = server_config_with(Arc::new(provider), &[]);
    }
    (server, client_config(true, &[]))
}

/// Shuttle records between `ours` and a buffered peer, in pieces of `piece`.
macro_rules! handshake {
    ($ours:expr, $peer:expr, $piece:expr) => {
        for _ in 0..16 {
            $ours.pump();
            let mut out = &$ours.take_output()[..];
            while !out.is_empty() {
                $peer.read_tls(&mut out).unwrap();
                $peer.process_new_packets().unwrap();
            }
            let mut sent = Vec::new();
            while $peer.wants_write() {
                $peer.write_tls(&mut sent).unwrap();
            }
            for piece in sent.chunks($piece) {
                $ours.receive(piece);
                $ours.pump();
            }
        }
        assert!(!$ours.is_handshaking(), "{:?}", $ours.failure());
    };
}

#[test]
fn a_client_exports_what_its_server_does() {
    for version in [ProtocolVersion::TLSv1_2, ProtocolVersion::TLSv1_3] {
        for piece in [1, 7, 16 * 1024] {
            let (server, client) = limited(version);
            let mut server = ServerConnection::new(server).unwrap();
            let mut client = TlsSession::client(client, localhost()).unwrap();
            assert_eq!(
                client.export_keying_material(32, LABEL, None),
                Err(ExportError::NotSecure)
            );
            handshake!(client, server, piece);
            assert_eq!(client.protocol_version(), Some(version));
            for context in CONTEXTS {
                let theirs = server
                    .export_keying_material([0; 80], LABEL, context)
                    .unwrap();
                let ours = client.export_keying_material(80, LABEL, context).unwrap();
                assert_eq!(ours, theirs, "{version:?} {context:?}");
            }
        }
    }
}

#[test]
fn a_server_exports_what_its_client_does() {
    for version in [ProtocolVersion::TLSv1_2, ProtocolVersion::TLSv1_3] {
        let (server, client) = limited(version);
        let mut client = ClientConnection::new(client, localhost()).unwrap();
        let mut server = TlsSession::server(server).unwrap();
        // The server speaks second, so the records of the client go first.
        let mut hello = Vec::new();
        client.write_tls(&mut hello).unwrap();
        server.receive(&hello);
        handshake!(server, client, 16 * 1024);
        assert_eq!(server.protocol_version(), Some(version));
        for context in CONTEXTS {
            let theirs = client
                .export_keying_material([0; 48], LABEL, context)
                .unwrap();
            let ours = server.export_keying_material(48, LABEL, context).unwrap();
            assert_eq!(ours, theirs, "{version:?} {context:?}");
        }
    }
}

#[test]
fn sessions_of_one_configuration_export_different_values() {
    let (server, client) = limited(ProtocolVersion::TLSv1_2);
    let values: Vec<_> = (0..3)
        .map(|_| {
            // The later ones resume the first.
            let mut peer = ServerConnection::new(server.clone()).unwrap();
            let mut ours = TlsSession::client(client.clone(), localhost()).unwrap();
            handshake!(ours, peer, 16 * 1024);
            let theirs = peer.export_keying_material([0; 32], LABEL, None).unwrap();
            let value = ours.export_keying_material(32, LABEL, None).unwrap();
            assert_eq!(value, theirs);
            value
        })
        .collect();
    assert!(values[0] != values[1] && values[1] != values[2] && values[0] != values[2]);
}

#[test]
fn what_openssl_refuses_is_refused() {
    let session = |version| {
        let (server, client) = limited(version);
        let mut server = ServerConnection::new(server).unwrap();
        let mut client = TlsSession::client(client, localhost()).unwrap();
        handshake!(client, server, 16 * 1024);
        client
    };
    let big = vec![0; 70_000];
    let old = session(ProtocolVersion::TLSv1_2);
    let refused = |label: &[u8]| old.export_keying_material(8, label, None);
    assert_eq!(refused(b"key expansion"), Err(ExportError::IllegalLabel));
    assert_eq!(refused(b"client finished"), Err(ExportError::IllegalLabel));
    assert_eq!(
        old.export_keying_material(8, LABEL, Some(&big)),
        Err(ExportError::InvalidArgument)
    );
    assert_eq!(
        old.export_keying_material(70_000, LABEL, None)
            .unwrap()
            .len(),
        70_000
    );
    let new = session(ProtocolVersion::TLSv1_3);
    assert!(new.export_keying_material(8, LABEL, Some(&big)).is_ok());
    assert!(new.export_keying_material(8, &[b'x'; 249], None).is_ok());
    assert_eq!(
        new.export_keying_material(8, &[b'x'; 250], None),
        Err(ExportError::IllegalLabel)
    );
    assert_eq!(
        new.export_keying_material(70_000, LABEL, None),
        Err(ExportError::Internal)
    );
}

#[test]
fn an_alert_or_a_split_record_does_not_hide_the_server_random() {
    let mut hello = vec![SERVER_HELLO, 0, 0, 40, 3, 3];
    hello.extend(1..=32);
    hello.extend([0; 6]);
    let mut records = vec![21, 3, 3, 0, 2, 1, 112];
    for part in hello.chunks(9) {
        records.extend([RECORD_HANDSHAKE, 3, 3, 0, part.len() as u8]);
        records.extend(part);
    }
    let expected: Vec<u8> = (1..=32).collect();
    assert_eq!(server_random(&records).unwrap().unwrap()[..], expected[..]);
    assert_eq!(server_random(&records[..20]), None);
}
