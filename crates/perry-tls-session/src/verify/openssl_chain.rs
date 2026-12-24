//! The verdict OpenSSL's `X509_verify_cert` reaches on a peer's chain, and
//! Node's code for it.
//!
//! webpki searches every path and names the first problem of the last one it
//! tried. OpenSSL commits to one chain, and Node's callback lets it run every
//! check on it, so the last failure is the one Node reports. The checks here
//! keep OpenSSL's order for that reason.

use perry_x509::{
    compare_to_validity, context_tag, encoded, extension, find_issuer, first, is_ca, may_sign,
    names_as_issuer, names_match, BasicConstraints, KeyUsage,
};
pub(super) use perry_x509::{Certificate, RawCertificate};
use rustls::pki_types::{TrustAnchor, UnixTime};
use std::cmp::Ordering;
use turnloop_tls::rustls;
use x509_cert::der::{
    asn1::{AnyRef, ObjectIdentifier},
    oid::AssociatedOid,
    Decode, Encode, Reader, SliceReader, Tag,
};
use x509_cert::ext::pkix::{ExtendedKeyUsage, NameConstraints, SubjectAltName};
use x509_cert::name::Name;
use x509_cert::spki::SubjectPublicKeyInfoOwned;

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

/// Which side of the connection the chain belongs to.
#[derive(Clone, Copy, Debug)]
pub(super) enum Purpose {
    Server,
    Client,
}

/// Whom one side trusts to be the other.
#[derive(Debug)]
pub(super) struct Trusted {
    /// The certificates of `ca`. As in OpenSSL's store, one that is not
    /// self-signed can be a link of the chain but not its end.
    pub(super) certificates: Vec<Certificate>,
    /// The built-in roots, of which only the name and key are kept.
    pub(super) anchors: std::sync::Arc<rustls::RootCertStore>,
    pub(super) purpose: Purpose,
    /// OpenSSL's `X509_V_FLAG_PARTIAL_CHAIN`: any of `certificates` can be the
    /// end of the chain.
    pub(super) partial_chain: bool,
}

pub(super) struct Verdict {
    pub(super) failure: Option<Cause>,
    /// Every property of the chain was checked here, signatures included, so
    /// that no failure means the chain is good.
    pub(super) complete: bool,
    /// A certificate writes its issuer's name in another way than the issuer
    /// does. webpki compares names byte by byte.
    pub(super) renamed: bool,
    /// The chain is the leaf alone, trusted although another one issued it.
    pub(super) trusted_leaf: bool,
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
        trusted_leaf: false,
        unchecked: false,
    };

    // build_chain: the trusted certificates first, then the presented ones
    // until a trusted one is found.
    let mut chain = vec![leaf];
    let mut reached_trusted = trusted.partial_chain && trusted.certificates.contains(leaf);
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
        let unused = |it: &&Certificate| !chain.contains(it);
        let known = trusted.certificates.iter().filter(unused);
        if let Some(issuer) = find_issuer(top, known, now.as_secs()) {
            reached_trusted = true;
            verdict.renamed |= !same_bytes(top, issuer);
            chain.push(issuer);
            continue;
        }
        let mut signers: Vec<_> = anchors(trusted, top).collect();
        if signers.is_empty() {
            let sent = untrusted.iter().filter(unused);
            let sent = find_issuer(top, sent, now.as_secs()).filter(|_| !reached_trusted);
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
    let partial = trusted.partial_chain && reached_trusted && !self_signed && anchor.is_none();
    verdict.trusted_leaf = partial && chain.len() == 1;
    if anchor.is_none() && !partial {
        match (self_signed, reached_trusted) {
            (true, true) => {}
            (true, false) if chain.len() == 1 => verdict.fail(SELF_SIGNED),
            (true, false) => verdict.fail(SELF_SIGNED_IN_CHAIN),
            (false, true) => verdict.fail(NO_ISSUER),
            (false, false) => verdict.fail(NO_LOCAL_ISSUER),
        }
    }

    verdict.check_extensions(&chain, trusted.purpose);
    let from_top = self_signed || trusted.partial_chain;
    verdict.internal_verify(&chain, from_top, anchor.as_ref(), now);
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
    let issuers: Vec<_> = issuers.iter().map(|issuer| issuer.der()).collect();
    issuers.concat()
}

/// What came after the leaf and can be an issuer, as DER one after another.
pub fn sent_issuers(sent: &[Vec<u8>]) -> Vec<u8> {
    let readable = |der: &&Vec<u8>| Certificate::from_der(der).is_some_and(|it| it.is_readable());
    let issuers: Vec<_> = sent.iter().skip(1).filter(readable).cloned().collect();
    issuers.concat()
}

impl Verdict {
    fn fail(&mut self, cause: Cause) {
        self.failure = Some(cause);
    }

    fn check_extensions(&mut self, chain: &[&Certificate], purpose: Purpose) {
        let (wanted, may_be_leaf): (_, fn(KeyUsage) -> bool) = match purpose {
            Purpose::Server => (SERVER_AUTH, KeyUsage::may_serve),
            Purpose::Client => (CLIENT_AUTH, KeyUsage::may_be_client),
        };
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
            let for_purpose = extension::<ExtendedKeyUsage>(certificate)
                .is_none_or(|usage| usage.0.contains(&wanted));
            let usable = if is_issuer {
                may_issue
            } else {
                extension::<KeyUsage>(certificate).is_none_or(may_be_leaf)
            };
            if !for_purpose || !usable {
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
    /// `from_top`: a top certificate without an issuer is no failure here.
    fn internal_verify(
        &mut self,
        chain: &[&Certificate],
        from_top: bool,
        anchor: Option<&SubjectPublicKeyInfoOwned>,
        now: UnixTime,
    ) {
        let last = chain.len() - 1;
        for (depth, certificate) in chain.iter().enumerate().rev() {
            if let Some(issuer) = chain.get(depth + 1) {
                if !may_sign(issuer) {
                    self.fail(MAY_NOT_SIGN);
                }
                self.check_signature(certificate, public_key(issuer));
            } else if let Some(key) = anchor {
                self.check_signature(certificate, key);
            } else if !from_top {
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
const CLIENT_AUTH: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.2");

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

fn out_of_validity(certificate: &Certificate, now: UnixTime) -> Option<Cause> {
    match compare_to_validity(now.as_secs(), certificate) {
        Ordering::Less => Some(NOT_YET_VALID),
        Ordering::Greater => Some(EXPIRED),
        Ordering::Equal => None,
    }
}

fn same_bytes(certificate: &Certificate, issuer: &Certificate) -> bool {
    let (tbs, issuer_tbs) = (certificate.tbs_certificate(), issuer.tbs_certificate());
    tbs.issuer() == issuer_tbs.subject()
}

/// Whether the key of `issuer` signed `certificate`, both DER. `None` when it
/// cannot be told.
pub fn der_signed_by(certificate: &[u8], issuer: &[u8]) -> Option<bool> {
    let issuer = Certificate::from_der(issuer)?;
    signed_by(&Certificate::from_der(certificate)?, public_key(&issuer))
}

/// The issuer of `certificate` among the DER `roots` for which [`signed_by`]
/// answers `wanted`.
pub fn issuing_root<'a>(
    certificate: &[u8],
    roots: &'a [rustls::pki_types::CertificateDer<'static>],
    wanted: Option<bool>,
) -> Option<&'a [u8]> {
    let certificate = Certificate::from_der(certificate)?;
    let issued = |root: &Certificate| {
        names_as_issuer(&certificate, root) && signed_by(&certificate, public_key(root)) == wanted
    };
    let parsed = roots.iter().filter_map(|root| Certificate::from_der(root));
    let issuers: Vec<_> = parsed.filter(issued).collect();
    let issuer = find_issuer(&certificate, &issuers, UnixTime::now().as_secs())?;
    let mut roots = roots.iter().map(|root| root.as_ref());
    roots.find(|root| *root == issuer.der())
}

/// The built-in roots that `certificate` names as its issuer, byte by byte.
fn anchors<'a>(
    trusted: &'a Trusted,
    certificate: &Certificate,
) -> impl Iterator<Item = &'a TrustAnchor<'static>> {
    let issuer = certificate.tbs_certificate().issuer().to_der().ok();
    let issuer = issuer.filter(|_| certificate.is_readable());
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
    let issuer = certificate.tbs_certificate().issuer();
    let issuer = certificate.is_readable().then(|| issuer.clone());
    let roots = trusted.anchors.roots.iter();
    roots.filter(move |root| {
        let name = AnyRef::new(Tag::Sequence, &root.subject).and_then(|name| name.to_der());
        let name = name.and_then(|name| Name::from_der(&name));
        matches!((&issuer, &name), (Some(issuer), Ok(name)) if names_match(issuer, name))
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
    encoded::<SubjectAltName, _>(certificate)
        .next()
        .map(|der| names(der).unwrap_or_else(|| vec![String::new()]))
        .unwrap_or_default()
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
