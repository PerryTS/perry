//! The certificate object of `getPeerCertificate()`, of a `checkServerIdentity`
//! callback and of `X509Certificate.prototype.toLegacyObject()`, and the text
//! Node gives a certificate's parts.

use super::{owned_string_array, ptr_value, set_rooted_object_field, string_value};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::{ObjectHeader, js_object_alloc, js_object_alloc_null_proto_ordinary};
use crate::value::{JSValue, TAG_UNDEFINED};
use perry_x509::{
    BasicConstraints, Certificate, encoded, extension, find_issuer, is_ca, may_sign,
    names_as_issuer,
};
use sha2::Digest;
use x509_cert::attr::AttributeTypeAndValue;
use x509_cert::certificate::{CertificateInner, Profile};
use x509_cert::der::asn1::{AnyRef, ObjectIdentifier, UintRef};
use x509_cert::der::{Decode, Encode, Reader, SliceReader, Tag, Tagged};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{AuthorityInfoAccessSyntax, ExtendedKeyUsage, SubjectAltName};
use x509_cert::name::Name;
use x509_cert::time::Time;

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

fn signature(certificate: &Certificate, issuer: &Certificate) -> i32 {
    let (der, issuer) = (certificate.der(), issuer.der());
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
    fn issuer_of(&self, certificate: &Certificate, wanted: i32) -> Option<Certificate> {
        let own: Vec<_> = certificates(self.certificates).collect();
        let signers = own.iter().filter(|issuer| {
            names_as_issuer(certificate, issuer) && signature(certificate, issuer) == wanted
        });
        let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let own = find_issuer(certificate, signers, now.as_secs());
        if own.is_some() || !self.default_roots {
            return own.cloned();
        }
        let issuing_root = ISSUING_ROOT.get()?;
        let der = certificate.der();
        let mut root = std::ptr::null();
        // SAFETY: the certificate is a live slice, and a root outlives the call.
        let root = unsafe {
            let length = issuing_root(der.as_ptr(), der.len(), wanted, &mut root);
            (length > 0).then(|| std::slice::from_raw_parts(root, length))
        };
        Certificate::from_der(root?)
    }
}

/// The certificates of a buffer that holds their DER one after another.
fn certificates(list: &[u8]) -> impl Iterator<Item = Certificate> + '_ {
    let mut reader = SliceReader::new(list).ok();
    std::iter::from_fn(move || reader.as_mut()?.tlv_bytes().ok()).filter_map(Certificate::from_der)
}

fn is_self_issued(certificate: &Certificate) -> bool {
    may_sign(certificate) && names_as_issuer(certificate, certificate)
}

/// The certificate at `der`, without its issuer. An empty object when it does
/// not parse.
pub fn certificate_object(der: &[u8]) -> f64 {
    match Certificate::from_der(der) {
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
    let Some(leaf) = Certificate::from_der(der) else {
        return ptr_value(js_object_alloc(0, 0));
    };
    let mut sent: Vec<_> = certificates(sent).collect();
    let mut chain = vec![leaf];
    let mut closed = is_self_issued(&chain[0]);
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
                    && may_sign(issuer)
                    && (is_ca(issuer) || !trusted.authorized)
                    && names_as_issuer(last, issuer)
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
                closed = is_self_issued(&chain[chain.len() - 1]);
                continue;
            }
            Some((None, Some(issuer))) => issuer,
            _ => break,
        };
        // A self-signed certificate that may not sign is followed by the
        // trusted copy of itself, and that copy once more by itself.
        let repeated = looked_up && issuer == *last;
        let seen = chain.contains(&issuer);
        if seen && issuer != *last {
            break;
        }
        closed = is_self_issued(&issuer);
        chain.push(issuer);
        looked_up = true;
        if repeated {
            break;
        }
    }

    let scope = RuntimeHandleScope::new();
    let objects: crate::gc::RootedSlice<'_> = chain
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
    use crate::buffer::bytes::{Brand, from_slice};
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
fn object(certificate: &Certificate) -> f64 {
    let der = certificate.der();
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
    let basic = extension::<BasicConstraints>(certificate);
    let is_ca = JSValue::bool(basic.is_some_and(|basic| basic.ca) && may_sign(certificate));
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
    let usages = extension::<ExtendedKeyUsage>(certificate).map(|usages| {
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
                let hex = perry_codec::hex::encode(exponent.as_bytes());
                let leading_zeros = modulus.as_bytes().first()?.leading_zeros();
                Some(Self {
                    modulus: Some(perry_codec::hex::encode_upper(modulus.as_bytes())),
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

/// OpenSSL's short names (`openssl list -objects`) by the last number of the
/// attribute's OID. x509-cert has a table too, with LDAP's names.
const X500_NAMES: [(u32, &str); 58] = [
    (3, "CN"),
    (4, "SN"),
    (5, "serialNumber"),
    (6, "C"),
    (7, "L"),
    (8, "ST"),
    (9, "street"),
    (10, "O"),
    (11, "OU"),
    (12, "title"),
    (13, "description"),
    (14, "searchGuide"),
    (15, "businessCategory"),
    (16, "postalAddress"),
    (17, "postalCode"),
    (18, "postOfficeBox"),
    (19, "physicalDeliveryOfficeName"),
    (20, "telephoneNumber"),
    (21, "telexNumber"),
    (22, "teletexTerminalIdentifier"),
    (23, "facsimileTelephoneNumber"),
    (24, "x121Address"),
    (25, "internationaliSDNNumber"),
    (26, "registeredAddress"),
    (27, "destinationIndicator"),
    (28, "preferredDeliveryMethod"),
    (29, "presentationAddress"),
    (30, "supportedApplicationContext"),
    (31, "member"),
    (32, "owner"),
    (33, "roleOccupant"),
    (34, "seeAlso"),
    (35, "userPassword"),
    (36, "userCertificate"),
    (37, "cACertificate"),
    (38, "authorityRevocationList"),
    (39, "certificateRevocationList"),
    (40, "crossCertificatePair"),
    (41, "name"),
    (42, "GN"),
    (43, "initials"),
    (44, "generationQualifier"),
    (45, "x500UniqueIdentifier"),
    (46, "dnQualifier"),
    (47, "enhancedSearchGuide"),
    (48, "protocolInformation"),
    (49, "distinguishedName"),
    (50, "uniqueMember"),
    (51, "houseIdentifier"),
    (52, "supportedAlgorithms"),
    (53, "deltaRevocationList"),
    (54, "dmdName"),
    (65, "pseudonym"),
    (72, "role"),
    (97, "organizationIdentifier"),
    (98, "c3"),
    (99, "n3"),
    (100, "dnsName"),
];
const PILOT_NAMES: [(u32, &str); 47] = [
    (1, "UID"),
    (2, "textEncodedORAddress"),
    (3, "mail"),
    (4, "info"),
    (5, "favouriteDrink"),
    (6, "roomNumber"),
    (7, "photo"),
    (8, "userClass"),
    (9, "host"),
    (10, "manager"),
    (11, "documentIdentifier"),
    (12, "documentTitle"),
    (13, "documentVersion"),
    (14, "documentAuthor"),
    (15, "documentLocation"),
    (20, "homeTelephoneNumber"),
    (21, "secretary"),
    (22, "otherMailbox"),
    (23, "lastModifiedTime"),
    (24, "lastModifiedBy"),
    (25, "DC"),
    (26, "aRecord"),
    (27, "pilotAttributeType27"),
    (28, "mXRecord"),
    (29, "nSRecord"),
    (30, "sOARecord"),
    (31, "cNAMERecord"),
    (37, "associatedDomain"),
    (38, "associatedName"),
    (39, "homePostalAddress"),
    (40, "personalTitle"),
    (41, "mobileTelephoneNumber"),
    (42, "pagerTelephoneNumber"),
    (43, "friendlyCountryName"),
    (44, "uid"),
    (45, "organizationalStatus"),
    (46, "janetMailbox"),
    (47, "mailPreferenceOption"),
    (48, "buildingName"),
    (49, "dSAQuality"),
    (50, "singleLevelQuality"),
    (51, "subtreeMinimumQuality"),
    (52, "subtreeMaximumQuality"),
    (53, "personalSignature"),
    (54, "dITRedirect"),
    (55, "audio"),
    (56, "documentPublisher"),
];
const PKCS9_NAMES: [(u32, &str); 15] = [
    (1, "emailAddress"),
    (2, "unstructuredName"),
    (3, "contentType"),
    (4, "messageDigest"),
    (5, "signingTime"),
    (6, "countersignature"),
    (7, "challengePassword"),
    (8, "unstructuredAddress"),
    (9, "extendedCertificateAttributes"),
    (14, "extReq"),
    (15, "SMIME-CAPS"),
    (16, "SMIME"),
    (20, "friendlyName"),
    (21, "localKeyID"),
    (52, "id-aa-CMSAlgorithmProtection"),
];

fn known_attribute(oid: &str) -> Option<&'static str> {
    let (arc, number) = oid.rsplit_once('.')?;
    let names: &[(u32, &str)] = match arc {
        "2.5.4" => &X500_NAMES,
        "0.9.2342.19200300.100.1" => &PILOT_NAMES,
        "1.2.840.113549.1.9" => &PKCS9_NAMES,
        "1.3.6.1.4.1.311.60.2.1" => &[
            (1, "jurisdictionL"),
            (2, "jurisdictionST"),
            (3, "jurisdictionC"),
        ],
        "1.2.643.100" => &[
            (1, "OGRN"),
            (3, "SNILS"),
            (5, "OGRNIP"),
            (111, "subjectSignTool"),
            (112, "issuerSignTool"),
            (113, "classSignTool"),
        ],
        "1.3.6.1.5.5.7.9" => &[
            (1, "id-pda-dateOfBirth"),
            (2, "id-pda-placeOfBirth"),
            (3, "id-pda-gender"),
            (4, "id-pda-countryOfCitizenship"),
            (5, "id-pda-countryOfResidence"),
        ],
        "1.2.643.3.131.1" => &[(1, "INN")],
        _ => return None,
    };
    let number = number.parse().ok()?;
    let position = names.binary_search_by_key(&number, |name| name.0).ok()?;
    Some(names[position].1)
}

/// OpenSSL's short name for a distinguished name's attribute, or its number.
pub fn attribute_short_name(oid: &str) -> String {
    known_attribute(oid).unwrap_or(oid).to_string()
}

/// A name inside another list, as OpenSSL writes it for RFC 2253: the last part
/// first, and what is not a text in hexadecimal.
fn directory_name(name: &Name) -> String {
    let part = |attribute: &AttributeTypeAndValue| {
        let oid = attribute.oid.to_string();
        let is_text = matches!(
            attribute.value.tag(),
            Tag::Utf8String
                | Tag::NumericString
                | Tag::PrintableString
                | Tag::TeletexString
                | Tag::Ia5String
                | Tag::UtcTime
                | Tag::GeneralizedTime
                | Tag::VisibleString
                | Tag::BmpString
        );
        let value = match known_attribute(&oid) {
            Some(_) if is_text => escaped_value(&attribute_value(attribute)),
            _ => {
                let der = attribute.value.to_der().unwrap_or_default();
                format!("#{}", perry_codec::hex::encode_upper(&der))
            }
        };
        format!("{}={value}", attribute_short_name(&oid))
    };
    let mut names: Vec<_> = name
        .iter_rdn()
        .map(|names| {
            let mut parts: Vec<_> = names.iter().map(part).collect();
            parts.reverse();
            parts.join("+")
        })
        .collect();
    names.reverse();
    names.join(",")
}

fn escaped_value(value: &str) -> String {
    let last = value.len().wrapping_sub(1);
    let mut text = String::new();
    for (at, char) in value.char_indices() {
        let is_special = match char {
            ',' | '+' | '"' | '\\' | '<' | '>' | ';' => true,
            // OpenSSL takes a value of one character by the rule for the last.
            '#' => at == 0 && last != 0,
            ' ' => at == 0 || at == last,
            _ => false,
        };
        if is_special {
            text.push('\\');
        }
        text.push(char);
    }
    text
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
        // OpenSSL reads one byte of these as one character, also above 0x7f.
        Tag::TeletexString
        | Tag::Ia5String
        | Tag::PrintableString
        | Tag::NumericString
        | Tag::VisibleString => bytes.iter().copied().map(char::from).collect(),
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
        number if negative => format!("-{}", perry_codec::hex::encode_upper(number)),
        number => perry_codec::hex::encode_upper(number),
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
            quoted(bytes, false)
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
            let name = directory_name(&name);
            let name = if quote {
                quoted(name.as_bytes(), true)
            } else {
                name
            };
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
/// (CVE-2021-44532). Only a text known to be `utf8` keeps what is not ASCII.
fn quoted(name: &[u8], utf8: bool) -> String {
    let is_plain = |byte: u8| (b' '..=b'~').contains(&byte) || (utf8 && byte >= 0x80);
    let is_safe = |byte: &u8| is_plain(*byte) && !matches!(byte, b'"' | b'\\' | b',' | b'\'');
    if name.iter().all(is_safe) {
        return String::from_utf8_lossy(name).into_owned();
    }
    let mut text = vec![b'"'];
    for &byte in name {
        match byte {
            b'"' | b'\\' => text.extend([b'\\', byte]),
            byte if byte == b',' || !is_plain(byte) => {
                text.extend(format!("\\u{byte:04x}").bytes());
            }
            byte => text.push(byte),
        }
    }
    text.push(b'"');
    String::from_utf8_lossy(&text).into_owned()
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
    fn what_does_not_parse_is_an_empty_object() {
        let object = certificate_chain_object(b"not DER", &[], NONE);
        let subject = field(object, "subject");
        assert!(JSValue::from_bits(subject.to_bits()).is_undefined());
    }
}
