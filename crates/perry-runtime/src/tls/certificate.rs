//! The certificate object of `getPeerCertificate()`, of a `checkServerIdentity`
//! callback and of `X509Certificate.prototype.toLegacyObject()`, and the text
//! Node gives a certificate's parts.

use super::{owned_string_array, ptr_value, set_rooted_object_field, string_value};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::{js_object_alloc, js_object_alloc_null_proto_ordinary, ObjectHeader};
use crate::value::{JSValue, TAG_UNDEFINED};
use sha2::Digest;
use x509_cert::attr::AttributeTypeAndValue;
use x509_cert::certificate::{CertificateInner, Profile, Raw};
use x509_cert::der::asn1::{AnyRef, ObjectIdentifier, UintRef};
use x509_cert::der::oid::AssociatedOid;
use x509_cert::der::{Decode, Encode, Reader, SliceReader, Tag, Tagged};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{
    AuthorityInfoAccessSyntax, AuthorityKeyIdentifier, ExtendedKeyUsage, KeyUsage, SubjectAltName,
    SubjectKeyIdentifier,
};
use x509_cert::name::Name;
use x509_cert::time::Time;

/// `Raw` reads what RFC 5280 forbids but OpenSSL accepts, such as a serial
/// number over 20 bytes.
type Certificate = CertificateInner<Raw>;

/// The path length is not limited to 255, as it is in x509-cert's type.
struct BasicConstraints {
    ca: bool,
}

impl AssociatedOid for BasicConstraints {
    const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.19");
}

impl<'a> Decode<'a> for BasicConstraints {
    type Error = x509_cert::der::Error;

    fn decode<R: Reader<'a>>(reader: &mut R) -> Result<Self, Self::Error> {
        reader.sequence(|reader| {
            let ca = Option::<bool>::decode(reader)?.unwrap_or(false);
            Option::<UintRef<'_>>::decode(reader)?;
            Ok(Self { ca })
        })
    }
}

struct Parsed<'a> {
    der: std::borrow::Cow<'a, [u8]>,
    certificate: Certificate,
}

impl<'a> Parsed<'a> {
    fn new(der: impl Into<std::borrow::Cow<'a, [u8]>>) -> Option<Self> {
        let der = der.into();
        let certificate = Certificate::from_der(&der).ok()?;
        Some(Self { der, certificate })
    }

    /// Whether the issuer's key is of the kind that makes such signatures.
    fn may_be_signed_by(&self, issuer: &Parsed<'_>) -> bool {
        const RSA: &str = "1.2.840.113549.1.1.";
        let signature = self.certificate.signature_algorithm().oid.to_string();
        let key = issuer.certificate.tbs_certificate();
        let key = key.subject_public_key_info().algorithm.oid.to_string();
        if signature.starts_with(RSA) {
            key.starts_with(RSA)
        } else if signature.starts_with("1.2.840.10045.4.") {
            key == "1.2.840.10045.2.1"
        } else {
            // Ed25519 and Ed448 name the key and the signature alike.
            !signature.starts_with("1.3.101.") || key == signature
        }
    }

    /// The issuer's name, then the key identifier and the kind of key, which
    /// tell apart two issuers with one name: OpenSSL's
    /// `ossl_x509_likely_issued`. `perry-ext-net/src/tls/openssl_chain.rs`
    /// follows the same rule to judge the chain.
    fn issued_by(&self, issuer: &Parsed<'_>) -> bool {
        let (tbs, issuer_tbs) = (
            self.certificate.tbs_certificate(),
            issuer.certificate.tbs_certificate(),
        );
        if !names_match(tbs.issuer(), issuer_tbs.subject()) || !self.may_be_signed_by(issuer) {
            return false;
        }
        let Some(authority) = extension::<AuthorityKeyIdentifier, _>(&self.certificate) else {
            return true;
        };
        let key = extension::<SubjectKeyIdentifier, _>(&issuer.certificate);
        let same_key = match (&authority.key_identifier, &key) {
            (Some(authority), Some(key)) => *authority == key.0,
            _ => true,
        };
        same_key
            && authority
                .authority_cert_serial_number
                .is_none_or(|serial| serial.as_bytes() == issuer_tbs.serial_number().as_bytes())
    }

    fn may_sign(&self) -> bool {
        extension::<KeyUsage, _>(&self.certificate).is_none_or(|usage| usage.key_cert_sign())
    }

    fn is_self_issued(&self) -> bool {
        self.may_sign() && self.issued_by(self)
    }

    fn is_ca(&self) -> bool {
        extension::<BasicConstraints, _>(&self.certificate).is_some_and(|basic| basic.ca)
    }
}

/// Whether two distinguished names are equal as OpenSSL's `X509_NAME_cmp`
/// compares them: by their text, without regard to its encoding, to the case of
/// ASCII letters or to how much space there is.
fn names_match(one: &Name, other: &Name) -> bool {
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

/// [`names_match`] for the crate that judges the chain, on the DER of both.
///
/// # Safety
///
/// Each pointer must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_names_match(
    one: *const u8,
    one_len: usize,
    other: *const u8,
    other_len: usize,
) -> i32 {
    // SAFETY: the caller's contract.
    let (one, other) = unsafe {
        (
            std::slice::from_raw_parts(one, one_len),
            std::slice::from_raw_parts(other, other_len),
        )
    };
    let names = (Name::from_der(one), Name::from_der(other));
    matches!(names, (Ok(one), Ok(other)) if names_match(&one, &other)).into()
}

/// Whether the key of the certificate `issuer` made the signature of the one at
/// `certificate`: 1 or 0, or -1 without an algorithm to tell.
pub type SignedBy = unsafe extern "C" fn(
    certificate: *const u8,
    certificate_len: usize,
    issuer: *const u8,
    issuer_len: usize,
) -> i32;

/// The default root that issued `certificate` and for which [`SignedBy`]
/// answers `wanted`. Returns the length of its DER, 0 for none; `root` receives
/// where it is, for as long as the program runs.
pub type IssuingRoot = unsafe extern "C" fn(
    certificate: *const u8,
    certificate_len: usize,
    wanted: i32,
    root: &mut *const u8,
) -> usize;

static SIGNED_BY: std::sync::OnceLock<SignedBy> = std::sync::OnceLock::new();
static ISSUING_ROOT: std::sync::OnceLock<IssuingRoot> = std::sync::OnceLock::new();

/// The runtime links no signature algorithm and does not know which roots the
/// verifier trusts, so the crate that made the handshake lends both.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_lend_verifier(signed_by: SignedBy, issuing_root: Option<IssuingRoot>) {
    let _ = SIGNED_BY.set(signed_by);
    if let Some(issuing_root) = issuing_root {
        let _ = ISSUING_ROOT.set(issuing_root);
    }
}

const SIGNED: i32 = 1;
const UNKNOWN: i32 = -1;

fn signature(certificate: &Parsed<'_>, issuer: &Parsed<'_>) -> i32 {
    let (der, issuer) = (&certificate.der, &issuer.der);
    SIGNED_BY.get().map_or(UNKNOWN, |signed_by| {
        // SAFETY: both are live slices.
        unsafe { signed_by(der.as_ptr(), der.len(), issuer.as_ptr(), issuer.len()) }
    })
}

/// Where the issuers a server did not send are looked up.
pub struct Trusted<'a> {
    /// The DER of each certificate, one after another.
    pub certificates: &'a [u8],
    pub default_roots: bool,
    /// The connection is authorized, so each of its issuers can be told from a
    /// certificate that only has the same name.
    pub authorized: bool,
}

impl Trusted<'_> {
    fn issuer_of(&self, certificate: &Parsed<'_>, wanted: i32) -> Option<Parsed<'static>> {
        let own = certificates(self.certificates)
            .filter_map(|der| Parsed::new(der.to_vec()))
            .find(|issuer| {
                certificate.issued_by(issuer) && signature(certificate, issuer) == wanted
            });
        if own.is_some() || !self.default_roots {
            return own;
        }
        let issuing_root = ISSUING_ROOT.get()?;
        let der = &certificate.der;
        let mut root = std::ptr::null();
        // SAFETY: the certificate is a live slice, and a root outlives the call.
        let root = unsafe {
            let length = issuing_root(der.as_ptr(), der.len(), wanted, &mut root);
            (length > 0).then(|| std::slice::from_raw_parts(root, length))
        };
        Parsed::new(root?)
    }
}

/// The certificates of a buffer that holds their DER one after another.
fn certificates(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut reader = SliceReader::new(list).ok();
    std::iter::from_fn(move || reader.as_mut()?.tlv_bytes().ok())
}

/// The certificate at `der`, without its issuer. An empty object when it does
/// not parse.
pub fn certificate_object(der: &[u8]) -> f64 {
    match Parsed::new(der) {
        Some(certificate) => object(&certificate),
        None => ptr_value(js_object_alloc(0, 0)),
    }
}

/// `getPeerCertificate(true)`: each `issuerCertificate` is taken from what the
/// peer `sent` after `der`, then from what the client trusts. A self-signed
/// certificate is its own issuer; one whose issuer is unknown has none.
///
/// Node takes any certificate that names as the issuer, so a server can put a
/// certificate it does not hold the key of into the chain a program pins. Here
/// the issuer's key made the signature, and on an authorized connection what
/// the peer sent must be a CA. A signature nobody can check shows its issuer
/// only where the connection is not authorized.
pub fn certificate_chain_object(der: &[u8], sent: &[u8], trusted: Trusted<'_>) -> f64 {
    let Some(leaf) = Parsed::new(der) else {
        return ptr_value(js_object_alloc(0, 0));
    };
    let mut sent: Vec<_> = certificates(sent).filter_map(Parsed::new).collect();
    let mut chain = vec![leaf];
    let mut closed = chain[0].is_self_issued();
    let mut looked_up = false;
    let accepted: &[i32] = if trusted.authorized {
        &[SIGNED]
    } else {
        &[SIGNED, UNKNOWN]
    };
    loop {
        let last = &chain[chain.len() - 1];
        let from_peer = |wanted: i32| {
            sent.iter().position(|issuer| {
                !looked_up
                    && issuer.may_sign()
                    && (issuer.is_ca() || !trusted.authorized)
                    && last.issued_by(issuer)
                    && signature(last, issuer) == wanted
            })
        };
        let found = accepted.iter().find_map(|&wanted| {
            let position = from_peer(wanted);
            let known = position.is_none() && !closed;
            let known = known.then(|| trusted.issuer_of(last, wanted)).flatten();
            (position.is_some() || known.is_some()).then_some((position, known))
        });
        let issuer = match found {
            Some((Some(position), _)) => {
                chain.push(sent.remove(position));
                closed = chain[chain.len() - 1].is_self_issued();
                continue;
            }
            Some((None, Some(issuer))) => issuer,
            _ => break,
        };
        // A self-signed certificate that may not sign is followed by the
        // trusted copy of itself, and that copy once more by itself.
        let repeated = looked_up && issuer.der == last.der;
        let seen = chain.iter().any(|known| known.der == issuer.der);
        if seen && issuer.der != last.der {
            break;
        }
        closed = issuer.is_self_issued();
        chain.push(issuer);
        looked_up = true;
        if repeated {
            break;
        }
    }

    let scope = RuntimeHandleScope::new();
    let objects: Vec<_> = chain
        .iter()
        .map(|certificate| scope.root_nanbox_f64(object(certificate)))
        .collect();
    for (index, certificate) in objects.iter().enumerate() {
        let issuer = match objects.get(index + 1) {
            Some(issuer) => issuer,
            None if closed => certificate,
            None => break,
        };
        let certificate = JSValue::from_bits(certificate.get_nanbox_f64().to_bits());
        let scope = RuntimeHandleScope::new();
        let certificate =
            scope.root_raw_mut_ptr(certificate.as_pointer::<ObjectHeader>().cast_mut());
        set(&certificate, "issuerCertificate", issuer.get_nanbox_f64());
    }
    objects[0].get_nanbox_f64()
}

fn set(object: &RuntimeHandle<'_>, name: &str, value: f64) {
    // SAFETY: every caller's handle roots an ordinary object.
    unsafe { set_rooted_object_field(object, name, value) }
}

fn set_text(object: &RuntimeHandle<'_>, name: &str, text: Option<String>) {
    let value = text.map_or(f64::from_bits(TAG_UNDEFINED), |text| string_value(&text));
    set(object, name, value);
}

fn set_bytes(object: &RuntimeHandle<'_>, name: &str, bytes: Option<&[u8]>) {
    use crate::buffer::bytes::{from_slice, Brand};
    let value = bytes.map_or(f64::from_bits(TAG_UNDEFINED), |bytes| {
        from_slice(Brand::Buffer, bytes)
    });
    #[cfg(test)]
    if crate::buffer::bytes::sabotage("tls_output") {
        crate::buffer::bytes::no_gc(|scope| {
            // SAFETY: nothing else has seen this buffer yet.
            if let Ok(bytes) = unsafe { crate::buffer::bytes::bytes_mut(value, scope) } {
                bytes[0] ^= 1;
            }
        });
    }
    set(object, name, value);
}

fn finish(object: &RuntimeHandle<'_>) -> f64 {
    object.with_mut_ptr(|object: *mut ObjectHeader| ptr_value(object))
}

/// Node's `X509ToObject`: every name is present, in this order.
fn object(parsed: &Parsed<'_>) -> f64 {
    let Parsed { der, certificate } = parsed;
    let tbs = certificate.tbs_certificate();
    let scope = RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(js_object_alloc(0, 20));
    set(&object, "subject", name_object(tbs.subject()));
    set(&object, "issuer", name_object(tbs.issuer()));
    set_text(&object, "subjectaltname", subject_alt_name(certificate));
    let access = info_access(certificate, false);
    let access = access.map_or(f64::from_bits(TAG_UNDEFINED), |entries| {
        grouped_object(entries, true)
    });
    set(&object, "infoAccess", access);
    let is_ca = JSValue::bool(parsed.is_ca() && parsed.may_sign());
    set(&object, "ca", f64::from_bits(is_ca.bits()));

    let key = PublicKey::of(certificate).unwrap_or_default();
    set_text(&object, "modulus", key.modulus);
    set_text(&object, "exponent", key.exponent);
    set_bytes(&object, "pubkey", key.encoded.as_deref());
    set(
        &object,
        "bits",
        key.bits.unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );

    let validity = tbs.validity();
    set_text(
        &object,
        "valid_from",
        Some(format_time(&validity.not_before)),
    );
    set_text(&object, "valid_to", Some(format_time(&validity.not_after)));
    let sha1 = colon_hex(&sha1::Sha1::digest(der));
    let sha256 = colon_hex(&sha2::Sha256::digest(der));
    let sha512 = colon_hex(&sha2::Sha512::digest(der));
    set_text(&object, "fingerprint", Some(sha1));
    set_text(&object, "fingerprint256", Some(sha256));
    set_text(&object, "fingerprint512", Some(sha512));
    let usages = extension::<ExtendedKeyUsage, _>(certificate).map(|usages| {
        let usages: Vec<_> = usages.0.iter().map(ToString::to_string).collect();
        owned_string_array(&usages)
    });
    let usages = usages.unwrap_or(f64::from_bits(TAG_UNDEFINED));
    set(&object, "ext_key_usage", usages);
    let serial = serial_number(tbs.serial_number().as_bytes());
    set_text(&object, "serialNumber", Some(serial));
    set_bytes(&object, "raw", Some(der));
    let (curve, nist) = key.curve.unzip();
    set_text(&object, "asn1Curve", curve);
    set_text(&object, "nistCurve", nist.flatten().map(Into::into));
    finish(&object)
}

fn name_object(name: &Name) -> f64 {
    let attributes = name.iter_rdn().flat_map(|names| names.iter());
    let entries = attributes.map(|attribute| {
        let oid = attribute.oid.to_string();
        (attribute_short_name(&oid), attribute_value(attribute))
    });
    grouped_object(entries.collect(), false)
}

/// An object without a prototype; a name with several values holds an array,
/// and with `arrays` so does one with a single value.
fn grouped_object(entries: Vec<(String, String)>, arrays: bool) -> f64 {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (name, value) in entries {
        match groups.iter_mut().find(|(known, _)| *known == name) {
            Some((_, values)) => values.push(value),
            None => groups.push((name, vec![value])),
        }
    }
    let scope = RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(js_object_alloc_null_proto_ordinary(groups.len() as u32));
    for (name, values) in &groups {
        let value = match values.as_slice() {
            [value] if !arrays => string_value(value),
            values => owned_string_array(values),
        };
        set(&object, name, value);
    }
    finish(&object)
}

/// What the object shows of an RSA or elliptic-curve key; Node shows nothing
/// of the others.
#[derive(Default)]
struct PublicKey {
    modulus: Option<String>,
    exponent: Option<String>,
    encoded: Option<Vec<u8>>,
    bits: Option<f64>,
    /// OpenSSL's name and NIST's.
    curve: Option<(String, Option<&'static str>)>,
}

const RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");

impl PublicKey {
    fn of(certificate: &Certificate) -> Option<Self> {
        let info = certificate.tbs_certificate().subject_public_key_info();
        let key = info.subject_public_key.as_bytes()?;
        match info.algorithm.oid.to_string().as_str() {
            // The second is a key that only makes RSA-PSS signatures.
            "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10" => {
                let (modulus, exponent) = SliceReader::new(key)
                    .ok()?
                    .sequence(|key| {
                        Ok::<_, x509_cert::der::Error>((
                            UintRef::decode(key)?,
                            UintRef::decode(key)?,
                        ))
                    })
                    .ok()?;
                // Node shows the RSA-PSS key as an ordinary RSA one.
                let mut info = info.clone();
                if info.algorithm.oid != RSA_ENCRYPTION {
                    info.algorithm.oid = RSA_ENCRYPTION;
                    info.algorithm.parameters = None;
                }
                let hex = perry_hex::encode(exponent.as_bytes());
                let leading_zeros = modulus.as_bytes().first()?.leading_zeros();
                Some(Self {
                    modulus: Some(perry_hex::encode_upper(modulus.as_bytes())),
                    exponent: Some(format!("0x{}", hex.trim_start_matches('0'))),
                    encoded: info.to_der().ok(),
                    bits: Some((modulus.as_bytes().len() * 8) as f64 - f64::from(leading_zeros)),
                    curve: None,
                })
            }
            "1.2.840.10045.2.1" => {
                let curve = info.algorithm.parameters.as_ref()?;
                let curve = curve.decode_as::<ObjectIdentifier>().ok()?;
                let (bits, name, nist) = curve_facts(&curve.to_string())?;
                Some(Self {
                    encoded: Some(key.to_vec()),
                    bits: Some(bits.into()),
                    curve: Some((name, nist)),
                    ..Self::default()
                })
            }
            _ => None,
        }
    }
}

/// The bits of a curve's order, OpenSSL's name for it and NIST's.
fn curve_facts(oid: &str) -> Option<(u32, String, Option<&'static str>)> {
    if let Some(number) = oid.strip_prefix("1.3.36.3.3.2.8.1.1.") {
        // An `r1` and a `t1` of each size.
        let index = number.parse::<usize>().ok()?.checked_sub(1)?;
        let bits = [160, 192, 224, 256, 320, 384, 512].get(index / 2)?;
        let form = ["r1", "t1"][index % 2];
        return Some((*bits, format!("brainpoolP{bits}{form}"), None));
    }
    let (bits, name, nist) = match oid {
        "1.2.840.10045.3.1.1" => (192, "prime192v1", Some("P-192")),
        "1.3.132.0.33" => (224, "secp224r1", Some("P-224")),
        "1.2.840.10045.3.1.7" => (256, "prime256v1", Some("P-256")),
        "1.3.132.0.34" => (384, "secp384r1", Some("P-384")),
        "1.3.132.0.35" => (521, "secp521r1", Some("P-521")),
        "1.3.132.0.10" => (256, "secp256k1", None),
        _ => return None,
    };
    Some((bits, name.to_string(), nist))
}

fn extension<T, P>(certificate: &CertificateInner<P>) -> Option<T>
where
    T: AssociatedOid + for<'a> Decode<'a>,
    P: Profile,
{
    T::from_der(encoded::<T, P>(certificate).next()?).ok()
}

fn encoded<T, P>(certificate: &CertificateInner<P>) -> impl Iterator<Item = &[u8]>
where
    T: AssociatedOid,
    P: Profile,
{
    let extensions = certificate.tbs_certificate().extensions();
    extensions
        .into_iter()
        .flatten()
        .filter(|extension| extension.extn_id == T::OID)
        .map(|extension| extension.extn_value.as_bytes())
}

/// OpenSSL's short name for a distinguished name's attribute, or its number.
pub fn attribute_short_name(oid: &str) -> String {
    match oid {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "2.5.4.13" => "description",
        "2.5.4.15" => "businessCategory",
        "2.5.4.17" => "postalCode",
        "2.5.4.41" => "name",
        "2.5.4.42" => "GN",
        "2.5.4.43" => "initials",
        "2.5.4.44" => "generationQualifier",
        "2.5.4.46" => "dnQualifier",
        "2.5.4.65" => "pseudonym",
        "2.5.4.97" => "organizationIdentifier",
        "0.9.2342.19200300.100.1.1" => "UID",
        "0.9.2342.19200300.100.1.25" => "DC",
        "1.2.840.113549.1.9.1" => "emailAddress",
        "1.2.840.113549.1.9.2" => "unstructuredName",
        "1.3.6.1.4.1.311.60.2.1.1" => "jurisdictionL",
        "1.3.6.1.4.1.311.60.2.1.2" => "jurisdictionST",
        "1.3.6.1.4.1.311.60.2.1.3" => "jurisdictionC",
        other => other,
    }
    .to_string()
}

pub fn attribute_value(attribute: &AttributeTypeAndValue) -> String {
    let bytes = attribute.value.value();
    match attribute.value.tag() {
        Tag::BmpString => {
            let units = bytes.chunks_exact(2);
            let units: Vec<_> = units
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Tag::TeletexString => bytes.iter().copied().map(char::from).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `Jan  1 00:00:00 2020 GMT`.
pub fn format_time(time: &Time) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let time = time.to_date_time();
    let month = MONTHS[usize::from(time.month()).clamp(1, 12) - 1];
    format!(
        "{month} {:>2} {:02}:{:02}:{:02} {} GMT",
        time.day(),
        time.hour(),
        time.minutes(),
        time.seconds(),
        time.year()
    )
}

/// The number in an INTEGER's bytes, as OpenSSL's `BN_bn2hex` writes it: no
/// sign byte, and a minus before a negative one.
pub fn serial_number(bytes: &[u8]) -> String {
    let negative = bytes.first().is_some_and(|first| first & 0x80 != 0);
    let mut magnitude = bytes.to_vec();
    if negative {
        let mut carry = true;
        for byte in magnitude.iter_mut().rev() {
            let (value, overflow) = (!*byte).overflowing_add(carry.into());
            (*byte, carry) = (value, overflow);
        }
    }
    let zeros = magnitude.iter().take_while(|byte| **byte == 0).count();
    match &magnitude[zeros..] {
        [] => "0".into(),
        number if negative => format!("-{}", perry_hex::encode_upper(number)),
        number => perry_hex::encode_upper(number),
    }
}

/// A digest as Node's fingerprints write it.
pub fn colon_hex(bytes: &[u8]) -> String {
    let pairs: Vec<_> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    pairs.join(":")
}

/// The subject alternative names, `, ` between them. OpenSSL prints an empty
/// list as one empty DNS name.
pub fn subject_alt_name<P: Profile>(certificate: &CertificateInner<P>) -> Option<String> {
    let list = encoded::<SubjectAltName, _>(certificate).next()?;
    let names: Vec<_> = elements(list)?
        .iter()
        .map(|name| general_name(name, true))
        .collect::<Option<_>>()?;
    Some(if names.is_empty() {
        "DNS:".to_string()
    } else {
        names.join(", ")
    })
}

/// Each access method with its location, in the certificate's order. With
/// `quote`, a location is quoted as an alternative name is.
pub fn info_access<P: Profile>(
    certificate: &CertificateInner<P>,
    quote: bool,
) -> Option<Vec<(String, String)>> {
    let list = encoded::<AuthorityInfoAccessSyntax, _>(certificate).next()?;
    let entries = elements(list)?.into_iter().map(|entry| {
        let entry = entry.to_der().ok()?;
        let parts = elements(&entry)?;
        let [method, location] = parts.as_slice() else {
            return None;
        };
        let method = match method
            .decode_as::<ObjectIdentifier>()
            .ok()?
            .to_string()
            .as_str()
        {
            "1.3.6.1.5.5.7.48.1" => "OCSP".to_string(),
            "1.3.6.1.5.5.7.48.2" => "CA Issuers".to_string(),
            other => other.to_string(),
        };
        let location = general_name(location, quote)?;
        let (kind, value) = location.split_once(':').unwrap_or((&location, ""));
        Some((format!("{method} - {kind}"), value.to_string()))
    });
    entries.collect()
}

/// The elements of the SEQUENCE that `der` starts with.
fn elements(der: &[u8]) -> Option<Vec<AnyRef<'_>>> {
    let list = AnyRef::decode(&mut SliceReader::new(der).ok()?).ok()?;
    let mut reader = SliceReader::new(list.value()).ok()?;
    let mut elements = Vec::new();
    while !reader.is_finished() {
        elements.push(AnyRef::decode(&mut reader).ok()?);
    }
    Some(elements)
}

/// Read without x509-cert's check that a text is ASCII, which OpenSSL lacks.
fn general_name(name: &AnyRef<'_>, quote: bool) -> Option<String> {
    let text = |bytes: &[u8]| {
        if quote {
            quoted(bytes)
        } else {
            bytes.iter().copied().map(char::from).collect()
        }
    };
    let Tag::ContextSpecific { number, .. } = name.tag() else {
        return None;
    };
    match number.value() {
        1 => return Some(format!("email:{}", text(name.value()))),
        2 => return Some(format!("DNS:{}", text(name.value()))),
        3 => return Some("X400Name:<unsupported>".to_string()),
        6 => return Some(format!("URI:{}", text(name.value()))),
        _ => {}
    }
    Some(match GeneralName::from_der(&name.to_der().ok()?).ok()? {
        GeneralName::DirectoryName(name) => {
            let name = name.to_string();
            let name = if quote { quoted(name.as_bytes()) } else { name };
            format!("DirName:{name}")
        }
        GeneralName::RegisteredId(id) => format!("Registered ID:{id}"),
        GeneralName::IpAddress(address) => match *address.as_bytes() {
            [a, b, c, d] => format!("IP Address:{a}.{b}.{c}.{d}"),
            ref bytes if bytes.len() == 16 => {
                let groups = bytes.chunks_exact(2);
                let groups: Vec<_> = groups
                    .map(|pair| format!("{:X}", u16::from_be_bytes([pair[0], pair[1]])))
                    .collect();
                format!("IP Address:{}", groups.join(":"))
            }
            _ => "IP Address:<invalid>".to_string(),
        },
        GeneralName::OtherName(_) => "othername:<unsupported>".to_string(),
        _ => "EdiPartyName:<unsupported>".to_string(),
    })
}

/// Node quotes a name that could be read as more than one entry of the list,
/// so that a certificate cannot smuggle in a name its issuer never saw
/// (CVE-2021-44532).
fn quoted(name: &[u8]) -> String {
    let is_safe =
        |byte: &u8| (b' '..=b'~').contains(byte) && !matches!(byte, b'"' | b'\\' | b',' | b'\'');
    if name.iter().all(is_safe) {
        return String::from_utf8_lossy(name).into_owned();
    }
    let mut text = String::from("\"");
    for &byte in name {
        match byte {
            b'"' => text.push_str("\\\""),
            b'\\' => text.push_str("\\\\"),
            b',' | ..=0x1f | 0x7f.. => text.push_str(&format!("\\u{byte:04x}")),
            byte => text.push(char::from(byte)),
        }
    }
    text.push('"');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Trusted<'static> = Trusted {
        certificates: &[],
        default_roots: false,
        authorized: false,
    };

    fn field(object: f64, name: &str) -> f64 {
        let object = JSValue::from_bits(object.to_bits()).as_pointer::<ObjectHeader>();
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_get_field_by_name_f64(object, key)
    }

    #[test]
    fn a_serial_number_has_its_sign_and_no_sign_byte() {
        for (bytes, text) in [
            (&[0][..], "0"),
            (&[0, 0xa7, 0x35], "A735"),
            (&[0x0a], "0A"),
            (&[0xff], "-01"),
            (&[0x80], "-80"),
            (&[0xff, 0], "-0100"),
        ] {
            assert_eq!(serial_number(bytes), text);
        }
    }

    #[test]
    fn names_are_compared_by_their_text() {
        let name = |tag: u8, text: &[u8]| {
            let wrap = |tag, contents: &[u8]| [&[tag, contents.len() as u8], contents].concat();
            let value = wrap(tag, text);
            let attribute = wrap(0x30, &[&[6, 3, 0x55, 4, 3], value.as_slice()].concat());
            wrap(0x30, &wrap(0x31, &attribute))
        };
        let same = |one: &[u8], other: &[u8]| {
            // SAFETY: both are live slices.
            unsafe { js_tls_names_match(one.as_ptr(), one.len(), other.as_ptr(), other.len()) == 1 }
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

    #[test]
    fn what_does_not_parse_is_an_empty_object() {
        let object = certificate_chain_object(b"not DER", &[], NONE);
        let subject = field(object, "subject");
        assert!(JSValue::from_bits(subject.to_bits()).is_undefined());
    }
}
