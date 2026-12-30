//! The certificate in the argument of `new X509Certificate()`. As Node, it is read
//! as PEM first, with any text and other blocks before it, and then as DER. When
//! neither works the error is the one of the PEM.
use super::unsupported_key::{OCTET_STRING, OID, SEQUENCE, Value, next};
use super::*;
use perry_x509::RawCertificate;
use x509_cert::der::Decode;

/// An OpenSSL error: its number, library, reason and Node's `code`.
#[derive(Debug, PartialEq)]
pub(super) struct OpensslError(
    &'static str,
    &'static str,
    &'static str,
    pub(super) &'static str,
);

const NULL: u8 = 0x05;

const PEM: &str = "PEM routines";
const ASN1: &str = "asn1 encoding routines";

const NO_START_LINE: OpensslError = OpensslError(
    "0480006C",
    PEM,
    "no start line",
    "ERR_OSSL_PEM_NO_START_LINE",
);
const BAD_END_LINE: OpensslError =
    OpensslError("04800066", PEM, "bad end line", "ERR_OSSL_PEM_BAD_END_LINE");
const BAD_BASE64: OpensslError = OpensslError(
    "04800064",
    PEM,
    "bad base64 decode",
    "ERR_OSSL_PEM_BAD_BASE64_DECODE",
);
const NOT_PROC_TYPE: OpensslError = OpensslError(
    "0480006B",
    PEM,
    "not proc type",
    "ERR_OSSL_PEM_NOT_PROC_TYPE",
);
const WRONG_TAG: OpensslError =
    OpensslError("068000A8", ASN1, "wrong tag", "ERR_OSSL_ASN1_WRONG_TAG");
const TOO_LONG: OpensslError = OpensslError("0680009B", ASN1, "too long", "ERR_OSSL_ASN1_TOO_LONG");
const HEADER_TOO_LONG: OpensslError = OpensslError(
    "0680007B",
    ASN1,
    "header too long",
    "ERR_OSSL_ASN1_HEADER_TOO_LONG",
);
const FIELD_MISSING: OpensslError = OpensslError(
    "06800079",
    ASN1,
    "field missing",
    "ERR_OSSL_ASN1_FIELD_MISSING",
);
const INVALID_OBJECT: OpensslError = OpensslError(
    "068000D8",
    ASN1,
    "invalid object encoding",
    "ERR_OSSL_ASN1_INVALID_OBJECT_ENCODING",
);
const LENGTH_MISMATCH: OpensslError = OpensslError(
    "06800094",
    ASN1,
    "sequence length mismatch",
    "ERR_OSSL_ASN1_SEQUENCE_LENGTH_MISMATCH",
);
const NOT_ENCRYPTED: OpensslError = OpensslError(
    "0480006A",
    PEM,
    "not encrypted",
    "ERR_OSSL_PEM_NOT_ENCRYPTED",
);
const NOT_DEK_INFO: OpensslError =
    OpensslError("04800069", PEM, "not dek info", "ERR_OSSL_PEM_NOT_DEK_INFO");
const UNSUPPORTED_ENCRYPTION: OpensslError = OpensslError(
    "04800072",
    PEM,
    "unsupported encryption",
    "ERR_OSSL_PEM_UNSUPPORTED_ENCRYPTION",
);

impl OpensslError {
    /// Throws an `Error` with the own properties `library`, `reason` and `code`.
    pub(super) unsafe fn throw(&self) -> ! {
        let Self(number, library, reason, _) = *self;
        self.throw_with(format!("error:{number}:{library}::{reason}"))
    }

    unsafe fn throw_with(&self, message: impl AsRef<str>) -> ! {
        let Self(_, library, reason, code) = *self;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let text = message.as_ref();
        let text = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        // A throw skips destructors.
        drop(message);
        let error = perry_runtime::error::CoreError::error(text).root(&scope);
        for (name, value) in [("library", library), ("reason", reason), ("code", code)] {
            let object = perry_runtime::value::js_nanbox_get_pointer(error.value());
            set_object_string_field(object as *mut ObjectHeader, name.as_bytes(), value);
        }
        perry_runtime::exception::throw_core(error.error())
    }
}

/// The lines of a PEM text as OpenSSL reads them: at most 254 bytes at a time,
/// without the blanks and control characters at the end. A byte from 0x80 on
/// counts as one there: a C `char` is signed on x86 and on macOS.
struct Lines<'a> {
    rest: &'a [u8],
    /// Whether the last line went on after its 254 bytes.
    partial: bool,
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        const MAX: usize = 254;
        if self.rest.is_empty() {
            return None;
        }
        let window = &self.rest[..self.rest.len().min(MAX)];
        let end = window.iter().position(|&byte| byte == b'\n');
        let (line, rest) = self.rest.split_at(end.map_or(window.len(), |end| end + 1));
        self.rest = rest;
        self.partial = end.is_none() && line.len() == MAX;
        let length = line.iter().rposition(|&byte| byte as i8 > b' ' as i8);
        Some(&line[..length.map_or(0, |last| last + 1)])
    }
}

/// The header and the base64 of the PEM block called `label`, up to its end line.
fn pem_block(lines: &mut Lines, label: &[u8]) -> Result<(Vec<u8>, Vec<u8>), OpensslError> {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let (mut is_header, mut has_blank, mut is_last) = (false, false, false);
    loop {
        let continues = lines.partial;
        let line = lines.next().ok_or(BAD_END_LINE)?;
        is_header |= !has_blank && line.contains(&b':');
        if line.is_empty() {
            // One empty line ends the header.
            if !continues && std::mem::replace(&mut has_blank, true) {
                return Err(BAD_END_LINE);
            }
        } else if let Some(end) = line.strip_prefix(b"-----END ") {
            if end.strip_suffix(b"-----") != Some(label) {
                return Err(BAD_END_LINE);
            }
            return Ok(if is_header || has_blank {
                (before, after)
            } else {
                (after, before)
            });
        } else if is_last {
            return Err(BAD_END_LINE);
        } else if has_blank {
            // After a header, only the last line can be short, and none long.
            if line.len() > 64 {
                return Ok((before, Vec::new()));
            }
            is_last = line.len() < 64;
            after.extend_from_slice(line);
        } else {
            before.extend_from_slice(line);
            before.push(b'\n');
        }
    }
}

/// What follows `prefix` in `text`, without blanks at its start.
fn after<'a>(text: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let rest = text.strip_prefix(prefix)?;
    let blanks = rest.iter().take_while(|byte| matches!(byte, b' ' | b'\t'));
    Some(&rest[blanks.count()..])
}

/// Why a certificate cannot have the PEM header `header`. `Ok(false)` is a
/// failure without an error of its own.
fn check_header(header: &[u8]) -> Result<bool, OpensslError> {
    if header.is_empty() {
        return Ok(true);
    }
    let kind = after(header, b"Proc-Type:").ok_or(NOT_PROC_TYPE)?;
    let Some(kind) = after(kind, b"4,") else {
        return Ok(false);
    };
    let info = kind.strip_prefix(b"ENCRYPTED\n").ok_or(NOT_ENCRYPTED)?;
    after(info, b"DEK-Info:").ok_or(NOT_DEK_INFO)?;
    Err(UNSUPPORTED_ENCRYPTION)
}

/// The content of the first certificate block of `text`. A malformed block before
/// it is an error, whatever its label. `Ok(None)` is a failure without an error
/// of its own, such as a block with nothing in it.
fn pem_certificate(text: &[u8]) -> Result<Option<Vec<u8>>, OpensslError> {
    let mut lines = Lines {
        rest: text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text),
        partial: false,
    };
    while let Some(line) = lines.next() {
        let label = line.strip_prefix(b"-----BEGIN ");
        let Some(label) = label.and_then(|label| label.strip_suffix(b"-----")) else {
            continue;
        };
        let (header, mut base64) = pem_block(&mut lines, label)?;
        base64.retain(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
        // A `-` ends the data.
        if let Some(end) = base64.iter().position(|&byte| byte == b'-') {
            base64.truncate(end);
        }
        let mut der = Vec::new();
        // OpenSSL ignores the bits of the last character that no byte needs.
        match perry_codec::base64::engine::general_purpose::STANDARD.decode_vec(base64, &mut der) {
            Ok(()) | Err(perry_codec::base64::DecodeError::InvalidLastSymbol(..)) => {}
            Err(_) => return Err(BAD_BASE64),
        }
        if der.is_empty() {
            return Ok(None);
        }
        if matches!(
            label,
            b"CERTIFICATE" | b"X509 CERTIFICATE" | b"TRUSTED CERTIFICATE"
        ) {
            return Ok(check_header(&header)?.then_some(der));
        }
    }
    Err(NO_START_LINE)
}

/// Takes the first DER value off `input`.
fn value<'a>(input: &mut &'a [u8]) -> Result<Value<'a>, OpensslError> {
    if input.len() < 2 {
        return Err(HEADER_TOO_LONG);
    }
    next(input).ok_or(TOO_LONG)
}

/// Checks an object identifier: whole arcs, and none that starts with a zero.
fn check_object(object: Value) -> Result<(), OpensslError> {
    if object.tag != OID {
        return Err(WRONG_TAG);
    }
    let mut starts_arc = true;
    for &byte in object.content {
        if starts_arc && byte == 0x80 {
            return Err(INVALID_OBJECT);
        }
        starts_arc = byte < 0x80;
    }
    if object.content.is_empty() || !starts_arc {
        return Err(INVALID_OBJECT);
    }
    Ok(())
}

/// Checks an algorithm: its identifier and at most one parameter. OpenSSL reads
/// a parameter of any type; one that is not checked here is refused.
fn check_algorithm(algorithm: Value) -> Result<(), OpensslError> {
    if algorithm.tag != SEQUENCE {
        return Err(WRONG_TAG);
    }
    let mut fields = algorithm.content;
    if fields.is_empty() {
        return Err(FIELD_MISSING);
    }
    check_object(value(&mut fields)?)?;
    if fields.is_empty() {
        return Ok(());
    }
    let parameter = value(&mut fields)?;
    match parameter.tag {
        OID => check_object(parameter)?,
        NULL if parameter.content.is_empty() => {}
        // OpenSSL does not look into a sequence here either.
        SEQUENCE | OCTET_STRING => {}
        _ => return Err(WRONG_TAG),
    }
    if fields.is_empty() {
        Ok(())
    } else {
        Err(LENGTH_MISMATCH)
    }
}

/// Checks the trust settings after a certificate, a `CertAux`: trusted and
/// rejected uses, a name, a key identifier and other algorithms, all optional.
fn check_trust(mut rest: &[u8]) -> Result<(), OpensslError> {
    let settings = value(&mut rest)?;
    if settings.tag != SEQUENCE {
        return Err(WRONG_TAG);
    }
    let mut fields = settings.content;
    type Check = fn(Value) -> Result<(), OpensslError>;
    let mut order = [
        (SEQUENCE, Some(check_object as Check)),
        (0xa0, Some(check_object as Check)),
        (0x0c, None),
        (OCTET_STRING, None),
        (0xa1, Some(check_algorithm as Check)),
    ]
    .into_iter();
    while !fields.is_empty() {
        let field = value(&mut fields)?;
        let (_, item) = order.find(|(tag, _)| *tag == field.tag).ok_or(WRONG_TAG)?;
        let mut items = field.content;
        while let Some(check) = item.filter(|_| !items.is_empty()) {
            check(value(&mut items)?)?;
        }
    }
    Ok(())
}

/// The certificate at the start of `der`, its own bytes, and those after it.
fn der_certificate(mut der: &[u8]) -> Result<(RawCertificate, &[u8], &[u8]), OpensslError> {
    if der.first() != Some(&SEQUENCE) {
        return Err(WRONG_TAG);
    }
    let value = next(&mut der).ok_or(TOO_LONG)?;
    let certificate = RawCertificate::from_der(value.encoded).map_err(|_| WRONG_TAG)?;
    Ok((certificate, value.encoded, der))
}

/// The certificate in `input`, which is PEM or DER, and its bytes.
pub(super) fn read_certificate(input: &[u8]) -> Result<(RawCertificate, Vec<u8>), OpensslError> {
    let from_pem = || {
        let Some(der) = pem_certificate(input)? else {
            return Ok(None);
        };
        let (certificate, encoded, rest) = der_certificate(&der)?;
        if !rest.is_empty() {
            check_trust(rest)?;
        }
        Ok(Some((certificate, encoded.to_vec())))
    };
    let from_der =
        || der_certificate(input).map(|(certificate, encoded, _)| (certificate, encoded.to_vec()));
    match from_pem() {
        Ok(Some(certificate)) => Ok(certificate),
        Ok(None) => from_der(),
        Err(error) => from_der().map_err(|_| error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trust(hex: &str) -> Result<(), &'static str> {
        check_trust(&perry_codec::hex::decode(hex).unwrap()).map_err(|error| error.3)
    }

    #[test]
    fn trust_settings_are_checked_to_their_last_value() {
        for good in [
            "3000",
            "30053003060155",
            "30083006060155060155",
            "3006a0000c000400",
            "3002a100",
            "3007a1053003060155",
            "3009a10730050601550500",
            "3009a10730050601553000",
            "3009a10730050601550400",
            "300aa1083006060155060155",
        ] {
            assert_eq!(trust(good), Ok(()), "{good}");
        }
        const OBJECT: &str = "ERR_OSSL_ASN1_INVALID_OBJECT_ENCODING";
        const TAG: &str = "ERR_OSSL_ASN1_WRONG_TAG";
        for (bad, code) in [
            // An empty identifier, a cut one, and an arc that starts with a zero.
            ("300430020600", OBJECT),
            ("300530030601ff", OBJECT),
            ("30063004060255ff", OBJECT),
            ("3006300406028001", OBJECT),
            ("300730050603558001", OBJECT),
            ("3004a0020600", OBJECT),
            ("3006a10430020600", OBJECT),
            ("300aa1083006060155060180", OBJECT),
            // The algorithms.
            ("3004a1023000", "ERR_OSSL_ASN1_FIELD_MISSING"),
            ("3006a10430020500", TAG),
            ("3005a103060155", TAG),
            ("3005a103300106", "ERR_OSSL_ASN1_HEADER_TOO_LONG"),
            (
                "300ba109300706015505000500",
                "ERR_OSSL_ASN1_SEQUENCE_LENGTH_MISMATCH",
            ),
            // A NULL with content, and a parameter of a type that is not read.
            ("300aa1083006060155050100", TAG),
            ("3009a10730050601550100", TAG),
        ] {
            assert_eq!(trust(bad), Err(code), "{bad}");
        }
    }

    #[test]
    fn the_message_is_dropped_before_the_throw() {
        struct Message<'a>(&'a std::cell::Cell<bool>);
        impl AsRef<str> for Message<'_> {
            fn as_ref(&self) -> &str {
                "message"
            }
        }
        impl Drop for Message<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        crate::test_runtime::initialize();
        let dropped = std::cell::Cell::new(false);
        let thrown: Result<(), f64> = perry_runtime::exception::catch_js_throw(|| unsafe {
            NO_START_LINE.throw_with(Message(&dropped))
        });
        assert!(thrown.is_err());
        assert!(dropped.get());
    }

    /// Node does so where a C `char` is signed; elsewhere it may refuse them, so
    /// no parity case has these bytes.
    #[test]
    fn bytes_from_0x80_at_the_end_of_a_line_are_ignored() {
        let read = |begin: &[u8], body: &[u8], end: &[u8]| {
            let text = [
                b"-----BEGIN CERTIFICATE-----",
                begin,
                b"\nMAA=",
                body,
                b"\n-----END CERTIFICATE-----",
                end,
                b"\n",
            ];
            pem_certificate(&text.concat())
        };
        let der = || Ok(Some(vec![0x30, 0]));
        for byte in 0x80..=0xff {
            assert_eq!(read(b"", b"", &[byte]), der(), "END {byte:#x}");
            assert_eq!(read(&[byte], b"", b""), der(), "BEGIN {byte:#x}");
            assert_eq!(read(b"", &[byte], b""), der(), "base64 {byte:#x}");
        }
        let space = "\u{a0}".as_bytes();
        assert_eq!(read(space, space, space), der());
        // Before other text they are part of the line.
        assert_eq!(read(b"", b"", b"\xa0x"), Err(BAD_END_LINE));
        assert_eq!(read(b"", b"\xa0AAAA", b""), Err(BAD_BASE64));
    }
}
