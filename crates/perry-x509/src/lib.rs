//! OpenSSL's rules on which certificate issued which. The TLS verifier judges a
//! chain by them and `getPeerCertificate(true)` shows one, so both must reach
//! the same issuer.

use std::cmp::Ordering;
use x509_cert::Version;
use x509_cert::attr::AttributeTypeAndValue;
use x509_cert::certificate::{CertificateInner, Profile, Raw};
use x509_cert::der::{
    Decode, Reader, SliceReader, Tag, Tagged,
    asn1::{AnyRef, BitStringRef, IntRef, ObjectIdentifier, OctetStringRef, UintRef},
    oid::AssociatedOid,
};
use x509_cert::ext::pkix::{
    CrlDistributionPoints, ExtendedKeyUsage, IssuerAltName, NameConstraints, SubjectAltName,
    SubjectKeyIdentifier, name::GeneralName,
};
use x509_cert::name::Name;

/// A certificate as OpenSSL reads one: `Raw` does not apply RFC 5280's limits,
/// such as the length of a serial number.
pub type RawCertificate = CertificateInner<Raw>;

#[derive(Clone, Debug, PartialEq)]
pub struct Certificate {
    parsed: RawCertificate,
    /// Encoding `parsed` again need not give the same bytes.
    der: Vec<u8>,
    /// Every extension OpenSSL reads ahead is there at most once and parses.
    /// It takes any other certificate neither as an issuer nor as issued.
    readable: bool,
}

impl Certificate {
    pub fn from_der(der: &[u8]) -> Option<Self> {
        let parsed = RawCertificate::from_der(der).ok()?;
        let readable = is_readable::<KeyUsage>(&parsed)
            && is_readable::<ExtendedKeyUsage>(&parsed)
            && is_readable::<BasicConstraints>(&parsed)
            && is_readable::<AuthorityKeyIdentifier>(&parsed)
            && is_readable::<SubjectKeyIdentifier>(&parsed)
            && is_readable::<SubjectAltName>(&parsed)
            && is_readable::<NameConstraints>(&parsed)
            && is_readable::<CrlDistributionPoints>(&parsed)
            && is_readable::<ProxyCertInfo>(&parsed)
            && !(is_proxy(&parsed) && has_what_no_proxy_may(&parsed));
        Some(Self {
            parsed,
            der: der.to_vec(),
            readable,
        })
    }

    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// False for a certificate that neither issues nor is issued.
    pub fn is_readable(&self) -> bool {
        self.readable
    }

    /// The encoded TBSCertificate, which is what the issuer signed.
    pub fn signed(&self) -> Option<&[u8]> {
        let fields = AnyRef::from_der(&self.der).ok()?.value();
        SliceReader::new(fields).ok()?.tlv_bytes().ok()
    }
}

impl std::ops::Deref for Certificate {
    type Target = RawCertificate;

    fn deref(&self) -> &RawCertificate {
        &self.parsed
    }
}

/// The first eight bits; OpenSSL takes any length but none.
#[derive(Clone, Copy)]
pub struct KeyUsage(u8);

impl KeyUsage {
    pub fn may_serve(self) -> bool {
        const SIGNATURE_ENCIPHERMENT_OR_AGREEMENT: u8 = 0b1010_1000;
        self.0 & SIGNATURE_ENCIPHERMENT_OR_AGREEMENT != 0
    }

    pub fn may_be_client(self) -> bool {
        const SIGNATURE_OR_AGREEMENT: u8 = 0b1000_1000;
        self.0 & SIGNATURE_OR_AGREEMENT != 0
    }

    fn digital_signature(self) -> bool {
        self.0 & 0b1000_0000 != 0
    }

    pub fn key_cert_sign(self) -> bool {
        self.0 & 0b0000_0100 != 0
    }
}

impl AssociatedOid for KeyUsage {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.15");
}

impl<'a> Decode<'a> for KeyUsage {
    type Error = x509_cert::der::Error;

    fn decode<R: Reader<'a>>(reader: &mut R) -> Result<Self, Self::Error> {
        let bits = BitStringRef::decode(reader)?.raw_bytes().first().copied();
        bits.map(Self)
            .ok_or_else(|| Tag::BitString.value_error().into())
    }
}

#[derive(Default)]
struct AuthorityKeyIdentifier {
    key: Option<Vec<u8>>,
    /// The first directory name among the names of the issuer's issuer.
    issuer: Option<Name>,
    serial: Option<Vec<u8>>,
}

impl AssociatedOid for AuthorityKeyIdentifier {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.35");
}

impl<'a> Decode<'a> for AuthorityKeyIdentifier {
    type Error = x509_cert::der::Error;

    fn decode<R: Reader<'a>>(reader: &mut R) -> Result<Self, Self::Error> {
        reader.sequence(|fields| {
            let mut found = Self::default();
            while !fields.is_finished() {
                let field = AnyRef::decode(fields)?;
                match context_tag(&field) {
                    Some(0) => found.key = Some(field.value().to_vec()),
                    Some(1) => {
                        let mut names = field.value().to_vec();
                        if !relax_texts(&mut names, MAX_NESTING) {
                            return Err(field.tag().value_error().into());
                        }
                        let mut names = SliceReader::new(&names)?;
                        while !names.is_finished() {
                            if let GeneralName::DirectoryName(name) =
                                GeneralName::decode(&mut names)?
                            {
                                found.issuer.get_or_insert(name);
                            }
                        }
                    }
                    Some(2) => found.serial = Some(field.value().to_vec()),
                    _ => return Err(field.tag().value_error().into()),
                }
            }
            Ok(found)
        })
    }
}

/// The path length is not limited to 255, as it is in x509-cert's type.
pub struct BasicConstraints {
    pub ca: bool,
    pub path_length: Option<usize>,
}

impl AssociatedOid for BasicConstraints {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.19");
}

impl<'a> Decode<'a> for BasicConstraints {
    type Error = x509_cert::der::Error;

    fn decode<R: Reader<'a>>(reader: &mut R) -> Result<Self, Self::Error> {
        reader.sequence(|reader| {
            let ca = Option::<bool>::decode(reader)?.unwrap_or(false);
            let path_length = Option::<UintRef<'_>>::decode(reader)?.map(|length| {
                let bytes = length.as_bytes().iter();
                bytes.fold(0, |sum: usize, byte| {
                    sum.saturating_mul(256).saturating_add(usize::from(*byte))
                })
            });
            Ok(Self { ca, path_length })
        })
    }
}

/// RFC 3820: a certificate that an ordinary one, no authority, issued.
struct ProxyCertInfo;

impl AssociatedOid for ProxyCertInfo {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.1.14");
}

impl<'a> Decode<'a> for ProxyCertInfo {
    type Error = x509_cert::der::Error;

    fn decode<R: Reader<'a>>(reader: &mut R) -> Result<Self, Self::Error> {
        reader.sequence(|info| {
            Option::<IntRef<'_>>::decode(info)?;
            info.sequence(|policy| {
                <ObjectIdentifier>::decode(policy)?;
                Option::<&OctetStringRef>::decode(policy)?;
                Ok::<_, Self::Error>(Self)
            })
        })
    }
}

fn is_proxy(certificate: &RawCertificate) -> bool {
    encoded::<ProxyCertInfo, _>(certificate).next().is_some()
}

/// An authority's constraints or another name.
fn has_what_no_proxy_may(certificate: &RawCertificate) -> bool {
    let constraints = encoded::<BasicConstraints, _>(certificate).find_map(first);
    constraints.is_some_and(|constraints: BasicConstraints| constraints.ca)
        || encoded::<SubjectAltName, _>(certificate).next().is_some()
        || encoded::<IssuerAltName, _>(certificate).next().is_some()
}

/// OpenSSL's `check_ca`: what may stand above the leaf.
pub fn is_ca(certificate: &Certificate) -> bool {
    if !may_sign(certificate) {
        return false;
    }
    match extension::<BasicConstraints>(certificate) {
        Some(constraints) => constraints.ca,
        None => {
            extension::<KeyUsage>(certificate).is_some()
                || (certificate.tbs_certificate().version() == Version::V1
                    && names_as_issuer(certificate, certificate))
        }
    }
}

/// No key usage forbids the certificate to sign others.
pub fn may_sign(certificate: &Certificate) -> bool {
    extension::<KeyUsage>(certificate).is_none_or(KeyUsage::key_cert_sign)
}

/// Whether `now`, in seconds since 1970, is before, in or after the
/// certificate's validity period.
pub fn compare_to_validity(now: u64, certificate: &Certificate) -> Ordering {
    let validity = certificate.tbs_certificate().validity();
    if now < validity.not_before.to_unix_duration().as_secs() {
        Ordering::Less
    } else if now > validity.not_after.to_unix_duration().as_secs() {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// The first of `candidates` in its validity period that names as the issuer,
/// else the one that expired last.
pub fn find_issuer<'a>(
    certificate: &Certificate,
    candidates: impl IntoIterator<Item = &'a Certificate>,
    now: u64,
) -> Option<&'a Certificate> {
    let mut issuers = candidates
        .into_iter()
        .filter(|candidate| names_as_issuer(certificate, candidate));
    let end = |issuer: &Certificate| {
        let validity = issuer.tbs_certificate().validity();
        validity.not_after.to_unix_duration()
    };
    let mut latest: Option<&Certificate> = None;
    issuers
        .find(|issuer| {
            if latest.is_none_or(|known| end(issuer) > end(known)) {
                latest = Some(issuer);
            }
            compare_to_validity(now, issuer).is_eq()
        })
        .or(latest)
}

/// OpenSSL's `X509_check_issued`: the issuer's name, then the authority key
/// identifier and the kind of key, which tell apart two issuers with one name.
/// An identifier either certificate lacks does not count against the pair.
pub fn names_as_issuer(certificate: &Certificate, issuer: &Certificate) -> bool {
    if !certificate.readable || !issuer.readable || !may_be_signed_by(certificate, issuer) {
        return false;
    }
    let authority = extension::<AuthorityKeyIdentifier>(certificate);
    let (tbs, issuer_tbs) = (certificate.tbs_certificate(), issuer.tbs_certificate());
    if !names_match(tbs.issuer(), issuer_tbs.subject()) {
        return false;
    }
    let Some(authority) = authority else {
        return true;
    };
    let subject = extension::<SubjectKeyIdentifier>(issuer);
    let same_key = match (authority.key, subject) {
        (Some(authority), Some(subject)) => authority == subject.0.as_bytes(),
        _ => true,
    };
    let serial = issuer_tbs.serial_number().as_bytes();
    same_key && authority.serial.is_none_or(|own| own == serial)
}

/// Whether the issuer's key is of the kind that makes such signatures. An
/// algorithm that is not listed is left to the signature's own check.
fn may_be_signed_by(certificate: &Certificate, issuer: &Certificate) -> bool {
    const RSA: &str = "1.2.840.113549.1.1.";
    let signature = certificate.signature_algorithm().oid.to_string();
    let key = issuer.tbs_certificate().subject_public_key_info();
    let key = key.algorithm.oid.to_string();
    if signature.starts_with(RSA) {
        key.starts_with(RSA)
    } else if signature.starts_with("1.2.840.10045.4.") {
        key == "1.2.840.10045.2.1"
    } else {
        // Ed25519 and Ed448 name the key and the signature alike.
        !signature.starts_with("1.3.101.") || key == signature
    }
}

/// What `X509Certificate.checkIssued` answers: OpenSSL's `X509_check_issued`.
/// Besides [`names_as_issuer`], the issuer's key usage allows it to sign, which
/// for a proxy certificate is what any signature needs, its key is of the kind the signature algorithm needs, and its own issuer is the
/// one that the authority key identifier names. The signature is not checked.
pub fn check_issued(certificate: &Certificate, issuer: &Certificate) -> bool {
    names_as_issuer(certificate, issuer)
        && if is_proxy(certificate) {
            extension::<KeyUsage>(issuer).is_none_or(KeyUsage::digital_signature)
        } else {
            may_sign(issuer)
        }
        && has_key_for_signature(certificate, issuer)
        && extension::<AuthorityKeyIdentifier>(certificate)
            .and_then(|authority| authority.issuer)
            .is_none_or(|name| names_match(&name, issuer.tbs_certificate().issuer()))
}

/// The signature algorithms are those that OpenSSL knows as such: with another
/// identifier no certificate is issued.
fn has_key_for_signature(certificate: &Certificate, issuer: &Certificate) -> bool {
    const RSA: &str = "1.2.840.113549.1.1.1";
    const RSA_PSS: &str = "1.2.840.113549.1.1.10";
    const DSA: &str = "1.2.840.10040.4.1";
    const EC: &str = "1.2.840.10045.2.1";
    let signature = certificate.tbs_certificate().signature().oid.to_string();
    let key = issuer.tbs_certificate().subject_public_key_info();
    let key = key.algorithm.oid.to_string();
    if let Some(last) = signature.strip_prefix("2.16.840.1.101.3.4.3.") {
        return match last.parse::<u32>() {
            Ok(1..=4) => key == DSA,
            Ok(9..=12) => key == EC,
            Ok(13..=16) => key == RSA,
            // ML-DSA and SLH-DSA name the key and the signature alike.
            Ok(17..=31) => key == signature,
            _ => false,
        };
    }
    match signature.as_str() {
        RSA_PSS => key == RSA || key == RSA_PSS,
        // MD2, MD4, MD5, SHA-1, SHA-2 and RIPEMD-160.
        "1.2.840.113549.1.1.2"
        | "1.2.840.113549.1.1.3"
        | "1.2.840.113549.1.1.4"
        | "1.2.840.113549.1.1.5"
        | "1.2.840.113549.1.1.11"
        | "1.2.840.113549.1.1.12"
        | "1.2.840.113549.1.1.13"
        | "1.2.840.113549.1.1.14"
        | "1.3.14.3.2.3"
        | "1.3.14.3.2.29"
        | "1.3.36.3.3.1.2" => key == RSA,
        "1.2.840.10045.4.1"
        | "1.2.840.10045.4.2"
        | "1.2.840.10045.4.3"
        | "1.2.840.10045.4.3.1"
        | "1.2.840.10045.4.3.2"
        | "1.2.840.10045.4.3.3"
        | "1.2.840.10045.4.3.4" => key == EC,
        "1.2.840.10040.4.3" => key == DSA,
        // Ed25519 and Ed448, alike too.
        "1.3.101.112" | "1.3.101.113" => key == signature,
        _ => false,
    }
}

/// Whether two distinguished names are equal as OpenSSL's `X509_NAME_cmp`
/// compares them: by their text, without regard to its encoding, to the case of
/// ASCII letters or to how much space there is.
pub fn names_match(one: &Name, other: &Name) -> bool {
    if one == other {
        return true;
    }
    let part = |attribute: &AttributeTypeAndValue| {
        let value = &attribute.value;
        match canonical_text(value.tag(), value.value()) {
            Some(text) => (attribute.oid, None, text),
            None => (attribute.oid, Some(value.tag()), value.value().to_vec()),
        }
    };
    let parts = |name: &Name| -> Vec<Vec<_>> {
        name.iter_rdn()
            .map(|names| {
                let mut parts: Vec<_> = names.iter().map(part).collect();
                parts.sort();
                parts
            })
            .collect()
    };
    one.iter_rdn().count() == other.iter_rdn().count() && parts(one) == parts(other)
}

/// `None` for what is compared as it is: not a text, or not a valid one.
fn canonical_text(tag: Tag, bytes: &[u8]) -> Option<Vec<u8>> {
    let units = |size: usize| {
        let units = bytes.chunks(size).map(move |unit| {
            let code = unit
                .iter()
                .fold(0, |code, byte| code << 8 | u32::from(*byte));
            char::from_u32(code).filter(|_| unit.len() == size)
        });
        units.collect::<Option<String>>()
    };
    let text = match tag {
        Tag::Utf8String | Tag::PrintableString | Tag::Ia5String | Tag::VisibleString => {
            std::str::from_utf8(bytes).ok()?.to_owned()
        }
        Tag::TeletexString => units(1)?,
        Tag::BmpString => units(2)?,
        _ => return None,
    };
    let is_space = |byte: &u8| byte.is_ascii_whitespace() || *byte == 0x0b;
    let words = text.as_bytes().split(is_space);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    Some(words.join(&b' ').to_ascii_lowercase())
}

/// `None` also for an extension that does not parse: see
/// [`Certificate::readable`].
pub fn extension<T: AssociatedOid + for<'a> Decode<'a>>(certificate: &Certificate) -> Option<T> {
    encoded::<T, _>(certificate).find_map(first)
}

pub fn context_tag(element: &AnyRef<'_>) -> Option<u32> {
    match element.tag() {
        Tag::ContextSpecific { number, .. } => Some(number.value()),
        _ => None,
    }
}

/// The value `der` starts with. OpenSSL does not look at what follows it.
pub fn first<'a, T: Decode<'a>>(der: &'a [u8]) -> Option<T> {
    T::decode(&mut SliceReader::new(der).ok()?).ok()
}

/// The extension is absent, or there once and parses.
fn is_readable<T: AssociatedOid + for<'a> Decode<'a>>(certificate: &RawCertificate) -> bool {
    let mut found = encoded::<T, _>(certificate);
    let parses = |der: &[u8]| {
        let mut der = der.to_vec();
        relax_texts(&mut der, MAX_NESTING) && first::<T>(&der).is_some()
    };
    found.next().is_none_or(parses) && found.next().is_none()
}

/// The peer chooses the nesting, and each level takes stack. A distinguished
/// name, the deepest structure these extensions define, takes a third of it.
const MAX_NESTING: usize = 30;

/// Makes the texts of a `GeneralName` ASCII, which x509-cert demands and
/// OpenSSL does not: an email address, a DNS name, a URI. An X.400 address,
/// which x509-cert lacks, becomes one of them. Only for a check of the
/// structure: the result has other names than the certificate. Returns false
/// for more than `depth` elements inside each other.
fn relax_texts(der: &mut [u8], depth: usize) -> bool {
    let mut rest = der;
    while let [tag, length, ..] = *rest {
        let (header, size) = match length {
            short @ ..0x80 => (2, usize::from(short)),
            long => {
                let header = 2 + usize::from(long & 0x7f);
                let bytes = rest.get(2..header).unwrap_or_default();
                let add = |size: usize, byte: &u8| size.saturating_mul(256) | usize::from(*byte);
                (header, bytes.iter().fold(0, add))
            }
        };
        let end = header.saturating_add(size);
        if end > rest.len() {
            return true;
        }
        let (element, after) = rest.split_at_mut(end);
        match tag {
            0x81 | 0x82 | 0x86 | 0xa3 => {
                element[0] = if tag == 0xa3 { 0x82 } else { tag };
                element[header..].iter_mut().for_each(|byte| *byte &= 0x7f);
            }
            _ if tag & 0x20 != 0
                && (depth == 0 || !relax_texts(&mut element[header..], depth - 1)) =>
            {
                return false;
            }
            _ => {}
        }
        rest = after;
    }
    true
}

/// The value of each extension of kind `T`.
pub fn encoded<T: AssociatedOid, P: Profile>(
    certificate: &CertificateInner<P>,
) -> impl Iterator<Item = &[u8]> {
    let extensions = certificate.tbs_certificate().extensions();
    extensions
        .into_iter()
        .flatten()
        .filter(|extension| extension.extn_id == T::OID)
        .map(|extension| extension.extn_value.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_compared_by_their_text() {
        let name = |tag: u8, text: &[u8]| {
            let wrap = |tag, contents: &[u8]| [&[tag, contents.len() as u8], contents].concat();
            let value = wrap(tag, text);
            let attribute = wrap(0x30, &[&[6, 3, 0x55, 4, 3], value.as_slice()].concat());
            wrap(0x30, &wrap(0x31, &attribute))
        };
        let same = |one: &[u8], other: &[u8]| {
            names_match(
                &Name::from_der(one).unwrap(),
                &Name::from_der(other).unwrap(),
            )
        };
        const UTF8: u8 = 0x0c;
        const PRINTABLE: u8 = 0x13;
        let known = name(UTF8, "Test É CA".as_bytes());
        assert!(same(&known, &name(UTF8, "  tEST É \t ca ".as_bytes())));
        assert!(same(&known, &name(0x14, b"Test \xc9 CA")));
        assert!(same(&known, &name(0x1e, b"\0T\0e\0s\0t\0 \0\xc9\0 \0C\0A")));
        assert!(same(&name(UTF8, b"A B"), &name(PRINTABLE, b"a b")));
        // Only ASCII letters lose their case, and a space is still a space.
        assert!(!same(&known, &name(UTF8, "Test é CA".as_bytes())));
        assert!(!same(&name(UTF8, b"A B"), &name(UTF8, b"AB")));
        // Not a text: its encoding counts.
        assert!(!same(&name(0x04, b"A"), &name(0x04, b"a")));
        assert!(!same(&name(UTF8, b"A"), &name(0x04, b"A")));
    }
}
