//! The verdict OpenSSL's `X509_verify_cert` reaches on a server's chain, and
//! Node's code for it.
//!
//! webpki searches every path and names the first problem of the last one it
//! tried. OpenSSL commits to one chain, and Node's callback lets it run every
//! check on it, so the last failure is the one Node reports. The checks here
//! keep OpenSSL's order for that reason.

use rustls::pki_types::{TrustAnchor, UnixTime};
use x509_cert::der::{
    asn1::{AnyRef, BitStringRef, ObjectIdentifier, UintRef},
    oid::AssociatedOid,
    Decode, Encode, Reader, SliceReader, Tag, Tagged,
};
use x509_cert::ext::pkix::{
    name::GeneralName, CrlDistributionPoints, ExtendedKeyUsage, NameConstraints, SubjectAltName,
    SubjectKeyIdentifier,
};
use x509_cert::name::Name;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::Version;

/// Node's `err.code` and OpenSSL's text for it.
pub(super) type Cause = (&'static str, &'static str);

const EXPIRED: Cause = ("CERT_HAS_EXPIRED", "certificate has expired");
const NOT_YET_VALID: Cause = ("CERT_NOT_YET_VALID", "certificate is not yet valid");
const BAD_SIGNATURE: Cause = ("CERT_SIGNATURE_FAILURE", "certificate signature failure");
const SELF_SIGNED: Cause = ("DEPTH_ZERO_SELF_SIGNED_CERT", "self-signed certificate");
const SELF_SIGNED_IN_CHAIN: Cause = (
    "SELF_SIGNED_CERT_IN_CHAIN",
    "self-signed certificate in certificate chain",
);
const NO_ISSUER: Cause = (
    "UNABLE_TO_GET_ISSUER_CERT",
    "unable to get issuer certificate",
);
const NO_LOCAL_ISSUER: Cause = (
    "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
    "unable to get local issuer certificate",
);
pub(super) const UNVERIFIED_LEAF: Cause = (
    "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    "unable to verify the first certificate",
);
const INVALID_CA: Cause = ("INVALID_CA", "invalid CA certificate");
const INVALID_PURPOSE: Cause = ("INVALID_PURPOSE", "unsuitable certificate purpose");
const PATH_TOO_LONG: Cause = ("PATH_LENGTH_EXCEEDED", "path length constraint exceeded");
/// `UNSPECIFIED` is Node's code for a failure it has no name for.
const MAY_NOT_SIGN: Cause = (
    "UNSPECIFIED",
    "key usage does not include certificate signing",
);
const UNHANDLED_EXTENSION: Cause = ("UNSPECIFIED", "unhandled critical extension");

/// A certificate as OpenSSL reads one: `Raw` does not apply RFC 5280's limits,
/// such as the length of a serial number.
pub(super) type RawCertificate =
    x509_cert::certificate::CertificateInner<x509_cert::certificate::Raw>;

#[derive(Debug, PartialEq)]
pub(super) struct Certificate {
    parsed: RawCertificate,
    /// Encoding `parsed` again need not give the same bytes.
    der: Vec<u8>,
    /// Every extension OpenSSL reads ahead is there at most once and parses.
    /// It takes any other certificate neither as an issuer nor as issued.
    readable: bool,
}

impl Certificate {
    pub(super) fn from_der(der: &[u8]) -> Option<Self> {
        let parsed = RawCertificate::from_der(der).ok()?;
        let readable = is_readable::<KeyUsage>(&parsed)
            && is_readable::<ExtendedKeyUsage>(&parsed)
            && is_readable::<BasicConstraints>(&parsed)
            && is_readable::<AuthorityKeyIdentifier>(&parsed)
            && is_readable::<SubjectKeyIdentifier>(&parsed)
            && is_readable::<SubjectAltName>(&parsed)
            && is_readable::<NameConstraints>(&parsed)
            && is_readable::<CrlDistributionPoints>(&parsed);
        Some(Self {
            parsed,
            der: der.to_vec(),
            readable,
        })
    }

    /// The encoded TBSCertificate, which is what the issuer signed.
    fn signed(&self) -> Option<&[u8]> {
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
struct KeyUsage(u8);

impl KeyUsage {
    fn may_serve(self) -> bool {
        const SIGNATURE_ENCIPHERMENT_OR_AGREEMENT: u8 = 0b1010_1000;
        self.0 & SIGNATURE_ENCIPHERMENT_OR_AGREEMENT != 0
    }

    fn key_cert_sign(self) -> bool {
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

/// The issuer's name is only checked, as it decides nothing here.
#[derive(Default)]
struct AuthorityKeyIdentifier {
    key: Option<Vec<u8>>,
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
                            GeneralName::decode(&mut names)?;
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
struct BasicConstraints {
    ca: bool,
    path_length: Option<usize>,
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

/// What a client trusts.
#[derive(Debug)]
pub(super) struct Trusted {
    /// The certificates of `ca`. As in OpenSSL's store, one that is not
    /// self-signed can be a link of the chain but not its end.
    pub(super) certificates: Vec<Certificate>,
    /// The built-in roots, of which only the name and key are kept.
    pub(super) anchors: std::sync::Arc<rustls::RootCertStore>,
}

pub(super) struct Verdict {
    pub(super) failure: Option<Cause>,
    /// Every property of the chain was checked here, signatures included, so
    /// that no failure means the chain is good.
    pub(super) complete: bool,
    /// A certificate writes its issuer's name in another way than the issuer
    /// does. webpki compares names byte by byte.
    pub(super) renamed: bool,
    /// This build has no algorithm for a signature of the chain.
    unchecked: bool,
}

/// `None` when a presented certificate does not parse; OpenSSL ends the
/// handshake there.
pub(super) fn judge<'a>(
    presented: impl IntoIterator<Item = &'a [u8]>,
    trusted: &Trusted,
    now: UnixTime,
) -> Option<Verdict> {
    let presented: Vec<Certificate> = presented
        .into_iter()
        .map(Certificate::from_der)
        .collect::<Option<_>>()?;
    let (leaf, untrusted) = presented.split_first()?;
    let mut verdict = Verdict {
        failure: None,
        complete: true,
        renamed: false,
        unchecked: false,
    };

    // build_chain: the trusted certificates first, then the presented ones
    // until a trusted one is found.
    let mut chain = vec![leaf];
    let mut reached_trusted = false;
    let mut anchor = None;
    let self_signed = loop {
        let top = chain[chain.len() - 1];
        if names_as_issuer(top, top) {
            // OpenSSL wants the same certificate. Of a built-in root only the
            // name and key are left to compare, so the rest must be signed.
            let root = || {
                anchors(trusted, top)
                    .find(|root| anchor_key(root).as_ref() == Some(public_key(top)))
            };
            if trusted.certificates.contains(top) {
                reached_trusted = true;
            } else if let Some(root) = root() {
                let signed = signed_by(top, public_key(top));
                verdict.complete &= signed.is_some() && root.name_constraints.is_none();
                reached_trusted |= signed != Some(false);
            }
            break true;
        }
        if let Some(issuer) = find_issuer(top, &trusted.certificates, &chain, now) {
            reached_trusted = true;
            verdict.renamed |= !same_bytes(top, issuer);
            chain.push(issuer);
            continue;
        }
        let mut signers: Vec<_> = anchors(trusted, top).collect();
        if signers.is_empty() {
            let sent = find_issuer(top, untrusted, &chain, now).filter(|_| !reached_trusted);
            if let Some(issuer) = sent {
                verdict.renamed |= !same_bytes(top, issuer);
                chain.push(issuer);
                continue;
            }
            signers = renamed_anchors(trusted, top).collect();
            verdict.renamed |= !signers.is_empty();
        }
        // Two roots can share a name; prefer the one that signed.
        let mut keys: Vec<_> = signers
            .into_iter()
            .filter_map(|root| Some((anchor_key(root)?, root.name_constraints.is_none())))
            .collect();
        if !keys.is_empty() {
            let signer = keys
                .iter()
                .position(|(key, _)| signed_by(top, key) == Some(true))
                .unwrap_or(0);
            let (key, unconstrained) = keys.swap_remove(signer);
            verdict.complete &= unconstrained;
            anchor = Some(key);
        }
        break false;
    };
    if anchor.is_none() {
        match (self_signed, reached_trusted) {
            (true, true) => {}
            (true, false) if chain.len() == 1 => verdict.fail(SELF_SIGNED),
            (true, false) => verdict.fail(SELF_SIGNED_IN_CHAIN),
            (false, true) => verdict.fail(NO_ISSUER),
            (false, false) => verdict.fail(NO_LOCAL_ISSUER),
        }
    }

    verdict.check_extensions(&chain);
    verdict.internal_verify(&chain, self_signed, anchor.as_ref(), now);
    if verdict.unchecked && verdict.failure.is_none() {
        verdict.fail(UNVERIFIED_LEAF);
    }
    Some(verdict)
}

/// Those of the `trusted` certificates that name as an issuer in the chain the
/// server sent, or as one of theirs, as DER one after another.
pub(super) fn trusted_issuers(sent: &[Vec<u8>], trusted: &Trusted) -> Vec<u8> {
    let sent: Vec<_> = sent
        .iter()
        .filter_map(|der| Certificate::from_der(der))
        .collect();
    let mut known: Vec<&Certificate> = sent.iter().collect();
    let mut issuers: Vec<&Certificate> = Vec::new();
    while let Some(issuer) = known.iter().find_map(|certificate| {
        let mut candidates = trusted.certificates.iter();
        candidates.find(|it| names_as_issuer(certificate, it) && !issuers.contains(it))
    }) {
        known.push(issuer);
        issuers.push(issuer);
    }
    let issuers: Vec<_> = issuers.iter().map(|issuer| issuer.der.as_slice()).collect();
    issuers.concat()
}

/// What came after the leaf and can be an issuer, as DER one after another.
pub(super) fn sent_issuers(sent: &[Vec<u8>]) -> Vec<u8> {
    let readable = |der: &&Vec<u8>| Certificate::from_der(der).is_some_and(|it| it.readable);
    let issuers: Vec<_> = sent.iter().skip(1).filter(readable).cloned().collect();
    issuers.concat()
}

impl Verdict {
    fn fail(&mut self, cause: Cause) {
        self.failure = Some(cause);
    }

    fn check_extensions(&mut self, chain: &[&Certificate]) {
        let mut path_length = 0;
        for (depth, certificate) in chain.iter().enumerate() {
            let is_issuer = depth > 0;
            let extensions = certificate.tbs_certificate().extensions();
            for extension in extensions.into_iter().flatten() {
                if extension.critical && !HANDLED_EXTENSIONS.contains(&extension.extn_id) {
                    self.fail(UNHANDLED_EXTENSION);
                }
                // Left to webpki.
                self.complete &= extension.extn_id != NameConstraints::OID;
            }
            let may_issue = is_ca(certificate);
            if is_issuer && !may_issue {
                self.fail(INVALID_CA);
            }
            let for_servers = extension::<ExtendedKeyUsage>(certificate)
                .is_none_or(|usage| usage.0.contains(&SERVER_AUTH));
            let usable = if is_issuer {
                may_issue
            } else {
                extension::<KeyUsage>(certificate).is_none_or(KeyUsage::may_serve)
            };
            if !for_servers || !usable {
                self.fail(INVALID_PURPOSE);
            }
            if is_issuer {
                let limit = extension::<BasicConstraints>(certificate)
                    .and_then(|constraints| constraints.path_length);
                if limit.is_some_and(|limit| path_length > limit) {
                    self.fail(PATH_TOO_LONG);
                }
                let names = certificate.tbs_certificate();
                path_length += usize::from(!names_match(names.subject(), names.issuer()));
            }
        }
    }

    /// Signatures and validity, from the top of the chain to the leaf.
    fn internal_verify(
        &mut self,
        chain: &[&Certificate],
        self_signed: bool,
        anchor: Option<&SubjectPublicKeyInfoOwned>,
        now: UnixTime,
    ) {
        let last = chain.len() - 1;
        for (depth, certificate) in chain.iter().enumerate().rev() {
            if let Some(issuer) = chain.get(depth + 1) {
                if extension::<KeyUsage>(issuer).is_some_and(|usage| !usage.key_cert_sign()) {
                    self.fail(MAY_NOT_SIGN);
                }
                self.check_signature(certificate, public_key(issuer));
            } else if let Some(key) = anchor {
                self.check_signature(certificate, key);
            } else if !self_signed {
                // With no issuer to check it, OpenSSL starts below the top.
                if last > 0 {
                    continue;
                }
                self.fail(UNVERIFIED_LEAF);
            }
            if let Some(cause) = out_of_validity(certificate, now) {
                self.fail(cause);
            }
        }
    }

    fn check_signature(&mut self, certificate: &Certificate, key: &SubjectPublicKeyInfoOwned) {
        match signed_by(certificate, key) {
            Some(true) => {}
            Some(false) => self.fail(BAD_SIGNATURE),
            None => self.unchecked = true,
        }
    }
}

const SERVER_AUTH: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.1");

/// OpenSSL's `X509_supported_extension`, without the obsolete ones.
const HANDLED_EXTENSIONS: [ObjectIdentifier; 10] = [
    KeyUsage::OID,
    ObjectIdentifier::new_unwrap("2.5.29.17"), // subjectAltName
    BasicConstraints::OID,
    NameConstraints::OID,
    ObjectIdentifier::new_unwrap("2.5.29.31"), // cRLDistributionPoints
    ObjectIdentifier::new_unwrap("2.5.29.32"), // certificatePolicies
    ObjectIdentifier::new_unwrap("2.5.29.33"), // policyMappings
    ObjectIdentifier::new_unwrap("2.5.29.36"), // policyConstraints
    ExtendedKeyUsage::OID,
    ObjectIdentifier::new_unwrap("2.5.29.54"), // inhibitAnyPolicy
];

/// OpenSSL's `check_ca`: what may stand above the leaf.
fn is_ca(certificate: &Certificate) -> bool {
    let usage = extension::<KeyUsage>(certificate);
    if usage.is_some_and(|usage| !usage.key_cert_sign()) {
        return false;
    }
    match extension::<BasicConstraints>(certificate) {
        Some(constraints) => constraints.ca,
        None => {
            usage.is_some()
                || (certificate.tbs_certificate().version() == Version::V1
                    && names_as_issuer(certificate, certificate))
        }
    }
}

fn out_of_validity(certificate: &Certificate, now: UnixTime) -> Option<Cause> {
    let validity = certificate.tbs_certificate().validity();
    let now = now.as_secs();
    if now < validity.not_before.to_unix_duration().as_secs() {
        Some(NOT_YET_VALID)
    } else if now > validity.not_after.to_unix_duration().as_secs() {
        Some(EXPIRED)
    } else {
        None
    }
}

/// The first of `candidates` in its validity period that names as the issuer,
/// else the one that expired last.
fn find_issuer<'a>(
    certificate: &Certificate,
    candidates: &'a [Certificate],
    chain: &[&Certificate],
    now: UnixTime,
) -> Option<&'a Certificate> {
    let mut issuers = candidates
        .iter()
        .filter(|candidate| names_as_issuer(certificate, candidate) && !chain.contains(candidate));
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
            out_of_validity(issuer, now).is_none()
        })
        .or(latest)
}

/// OpenSSL's `X509_check_issued`: the issuer's name, then the authority key
/// identifier and the kind of key, which tell apart two issuers with one name.
/// An identifier either certificate lacks does not count against the pair.
fn names_as_issuer(certificate: &Certificate, issuer: &Certificate) -> bool {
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

/// OpenSSL's `X509_NAME_cmp`, which the runtime has for the certificate object.
fn names_match(one: &Name, other: &Name) -> bool {
    if one == other {
        return true;
    }
    match (one.to_der(), other.to_der()) {
        (Ok(one), Ok(other)) => encoded_names_match(&one, &other),
        _ => false,
    }
}

fn encoded_names_match(one: &[u8], other: &[u8]) -> bool {
    unsafe extern "C" {
        fn js_tls_names_match(
            one: *const u8,
            one_len: usize,
            other: *const u8,
            other_len: usize,
        ) -> i32;
    }
    // SAFETY: both are live slices.
    unsafe { js_tls_names_match(one.as_ptr(), one.len(), other.as_ptr(), other.len()) != 0 }
}

fn same_bytes(certificate: &Certificate, issuer: &Certificate) -> bool {
    let (tbs, issuer_tbs) = (certificate.tbs_certificate(), issuer.tbs_certificate());
    tbs.issuer() == issuer_tbs.subject()
}

/// Whether the key of `issuer` signed `certificate`, both DER. `None` when it
/// cannot be told.
pub(super) fn der_signed_by(certificate: &[u8], issuer: &[u8]) -> Option<bool> {
    let issuer = Certificate::from_der(issuer)?;
    signed_by(&Certificate::from_der(certificate)?, public_key(&issuer))
}

/// The first of the DER `roots` that names as the issuer of `certificate` and
/// for which [`signed_by`] answers `wanted`.
pub(super) fn issuing_root<'a>(
    certificate: &[u8],
    roots: &'a [rustls::pki_types::CertificateDer<'static>],
    wanted: Option<bool>,
) -> Option<&'a [u8]> {
    let certificate = Certificate::from_der(certificate)?;
    let issued = |root: Certificate| {
        names_as_issuer(&certificate, &root) && signed_by(&certificate, public_key(&root)) == wanted
    };
    roots
        .iter()
        .map(|root| root.as_ref())
        .find(|root| Certificate::from_der(root).is_some_and(issued))
}

/// Whether the issuer's key is of the kind that makes such signatures. An
/// algorithm that is not listed is left to the signature's own check.
fn may_be_signed_by(certificate: &Certificate, issuer: &Certificate) -> bool {
    const RSA: &str = "1.2.840.113549.1.1.";
    let signature = certificate.signature_algorithm().oid.to_string();
    let key = public_key(issuer).algorithm.oid.to_string();
    if signature.starts_with(RSA) {
        key.starts_with(RSA)
    } else if signature.starts_with("1.2.840.10045.4.") {
        key == "1.2.840.10045.2.1"
    } else {
        // Ed25519 and Ed448 name the key and the signature alike.
        !signature.starts_with("1.3.101.") || key == signature
    }
}

/// The built-in roots that `certificate` names as its issuer, byte by byte.
fn anchors<'a>(
    trusted: &'a Trusted,
    certificate: &Certificate,
) -> impl Iterator<Item = &'a TrustAnchor<'static>> {
    let issuer = certificate.tbs_certificate().issuer().to_der().ok();
    let issuer = issuer.filter(|_| certificate.readable);
    // An anchor holds the contents of the name's SEQUENCE.
    let name = issuer.and_then(|der| Some(AnyRef::from_der(&der).ok()?.value().to_vec()));
    let roots = trusted.anchors.roots.iter();
    roots.filter(move |root| name.as_deref() == Some(root.subject.as_ref()))
}

/// [`anchors`] for a name in another encoding. It parses the name of every
/// root, so it runs only for a chain nothing else completes.
fn renamed_anchors<'a>(
    trusted: &'a Trusted,
    certificate: &Certificate,
) -> impl Iterator<Item = &'a TrustAnchor<'static>> {
    let issuer = certificate.tbs_certificate().issuer().to_der().ok();
    let issuer = issuer.filter(|_| certificate.readable);
    let roots = trusted.anchors.roots.iter();
    roots.filter(move |root| {
        let name = AnyRef::new(Tag::Sequence, &root.subject).and_then(|name| name.to_der());
        let same = |issuer| name.is_ok_and(|name| encoded_names_match(issuer, &name));
        issuer.as_deref().is_some_and(same)
    })
}

fn anchor_key(anchor: &TrustAnchor<'_>) -> Option<SubjectPublicKeyInfoOwned> {
    let contents = anchor.subject_public_key_info.as_ref();
    let der = AnyRef::new(Tag::Sequence, contents).ok()?.to_der().ok()?;
    SubjectPublicKeyInfoOwned::from_der(&der).ok()
}

fn public_key(certificate: &Certificate) -> &SubjectPublicKeyInfoOwned {
    certificate.tbs_certificate().subject_public_key_info()
}

/// `None` also for an extension that does not parse: see
/// [`Certificate::readable`].
fn extension<T: AssociatedOid + for<'a> Decode<'a>>(certificate: &Certificate) -> Option<T> {
    encoded::<T>(certificate).find_map(first)
}

fn context_tag(element: &AnyRef<'_>) -> Option<u32> {
    match element.tag() {
        Tag::ContextSpecific { number, .. } => Some(number.value()),
        _ => None,
    }
}

/// The value `der` starts with. OpenSSL does not look at what follows it.
fn first<'a, T: Decode<'a>>(der: &'a [u8]) -> Option<T> {
    T::decode(&mut SliceReader::new(der).ok()?).ok()
}

/// The extension is absent, or there once and parses.
fn is_readable<T: AssociatedOid + for<'a> Decode<'a>>(certificate: &RawCertificate) -> bool {
    let mut found = encoded::<T>(certificate);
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
                return false
            }
            _ => {}
        }
        rest = after;
    }
    true
}

/// The certificate's DNS names, if it lists any. Node takes an empty list for
/// one DNS name that covers nothing, and so is a list that does not parse here.
pub(super) fn dns_names(certificate: &RawCertificate) -> Vec<String> {
    let names = |der| {
        let list: AnyRef<'_> = first(der)?;
        let mut list = SliceReader::new(list.value()).ok()?;
        let mut names = Vec::new();
        if list.is_finished() {
            return None;
        }
        while !list.is_finished() {
            let name = AnyRef::decode(&mut list).ok()?;
            if context_tag(&name) == Some(2) {
                names.push(name.value().iter().copied().map(char::from).collect());
            }
        }
        Some(names)
    };
    encoded::<SubjectAltName>(certificate)
        .next()
        .map(|der| names(der).unwrap_or_else(|| vec![String::new()]))
        .unwrap_or_default()
}

fn encoded<T: AssociatedOid>(certificate: &RawCertificate) -> impl Iterator<Item = &[u8]> {
    let extensions = certificate.tbs_certificate().extensions();
    extensions
        .into_iter()
        .flatten()
        .filter(|extension| extension.extn_id == T::OID)
        .map(|extension| extension.extn_value.as_bytes())
}

/// `None` when this build has no algorithm for the signature.
fn signed_by(certificate: &Certificate, key: &SubjectPublicKeyInfoOwned) -> Option<bool> {
    if certificate.tbs_certificate().signature() != certificate.signature_algorithm() {
        return Some(false);
    }
    let signed = certificate.signed()?;
    let public_key = key.subject_public_key.as_bytes()?;
    let signature = certificate.signature().as_bytes()?;
    let key_algorithm = key.algorithm.to_der().ok()?;
    let signature_algorithm = certificate.signature_algorithm().to_der().ok()?;
    // rustls algorithm identifiers contain the SEQUENCE contents, not its TLV.
    let key_algorithm = AnyRef::from_der(&key_algorithm).ok()?;
    let signature_algorithm = AnyRef::from_der(&signature_algorithm).ok()?;
    let mut known = super::signature_algorithms()
        .all
        .iter()
        .filter(|algorithm| {
            algorithm.public_key_alg_id().as_ref() == key_algorithm.value()
                && algorithm.signature_alg_id().as_ref() == signature_algorithm.value()
        })
        .peekable();
    known.peek()?;
    Some(known.any(|algorithm| {
        algorithm
            .verify_signature(public_key, signed, signature)
            .is_ok()
    }))
}
