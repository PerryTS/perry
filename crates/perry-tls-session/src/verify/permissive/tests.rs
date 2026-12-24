use super::*;

fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let length = u8::try_from(body.len()).unwrap();
    let long_form: &[u8] = if length < 0x80 { &[] } else { &[0x81] };
    [&[tag], long_form, &[length], &body].concat()
}

struct Shape {
    version: u8,
    not_before: (u8, &'static [u8]),
    critical: u8,
}

const PLAIN: Shape = Shape {
    version: 2,
    not_before: (0x17, b"250101000000Z"),
    critical: 0xff,
};

fn certificate(shape: &Shape) -> Vec<u8> {
    let algorithm = tlv(0x30, &[b"\x06\x08\x2a\x86\x48\xce\x3d\x04\x03\x02"]);
    let cn = tlv(0x30, &[b"\x06\x03\x55\x04\x03\x0c\x01a"]);
    let name = tlv(0x30, &[&tlv(0x31, &[&cn])]);
    let (tag, date) = shape.not_before;
    let validity = tlv(0x30, &[&tlv(tag, &[date]), b"\x18\x0f99991231235959Z"]);
    let curve = b"\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07";
    let key = tlv(0x30, &[&tlv(0x30, &[curve]), b"\x03\x03\x00\x04\x01"]);
    let constraints = tlv(
        0x30,
        &[
            b"\x06\x03\x55\x1d\x13\x01\x01",
            &[shape.critical],
            b"\x04\x02\x30\x00",
        ],
    );
    let tbs = tlv(
        0x30,
        &[
            &[0xa0, 3, 2, 1, shape.version],
            b"\x02\x01\x05",
            &algorithm,
            &name,
            &validity,
            &name,
            &key,
            &tlv(0xa3, &[&tlv(0x30, &[&constraints])]),
        ],
    );
    tlv(0x30, &[&tbs, &algorithm, b"\x03\x03\x00\x30\x00"])
}

/// What `rejectUnauthorized: false` says of a server that sends `chain`.
fn accepts(chain: &[&[u8]]) -> bool {
    let chain: Vec<_> = chain.iter().map(|der| CertificateDer::from(*der)).collect();
    let name = ServerName::try_from("localhost").unwrap();
    AcceptAnyChain
        .verify_server_cert(
            &chain[0],
            &chain[1..],
            &name,
            &[],
            UnixTime::since_unix_epoch(Default::default()),
        )
        .is_ok()
}

#[test]
fn accepts_what_openssl_reads_and_the_parser_does_not() {
    let plain = certificate(&PLAIN);
    assert!(RawCertificate::from_der(&plain).is_ok());
    assert!(accepts(&[&plain]));
    let date = |tag, date| Shape {
        not_before: (tag, date),
        ..PLAIN
    };
    let shapes = [
        Shape {
            critical: 1,
            ..PLAIN
        },
        Shape {
            critical: 2,
            ..PLAIN
        },
        Shape {
            version: 3,
            ..PLAIN
        },
        date(0x18, b"19000101000000Z"),
        date(0x18, b"00000101000000Z"),
        date(0x18, b"20250101000000.5Z"),
        date(0x17, b"250101000000+0000"),
    ];
    for (index, shape) in shapes.iter().enumerate() {
        let der = certificate(shape);
        assert!(RawCertificate::from_der(&der).is_err(), "{index}");
        assert!(accepts(&[&der]), "leaf {index}");
        assert!(accepts(&[&plain, &der]), "intermediate {index}");
    }
}

/// Node ends the handshake at each of these.
#[test]
fn refuses_what_openssl_cannot_read() {
    let plain = certificate(&PLAIN);
    let mut longer = plain.clone();
    longer.push(0);
    let mut wrong_tag = plain.clone();
    let serial = plain
        .windows(3)
        .position(|bytes| bytes == [2, 1, 5])
        .unwrap();
    wrong_tag[serial] = 0x04;
    let garbage: &[u8] = b"no certificate at all";
    for bad in [garbage, b"", &plain[..plain.len() - 1], &longer, &wrong_tag] {
        assert!(!accepts(&[bad]), "{bad:02x?}");
        assert!(!accepts(&[&plain, bad]), "{bad:02x?}");
    }
}
