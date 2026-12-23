//! The signature check the runtime needs to tell the issuers of a client's
//! certificate from others with the same name.

use x509_cert::der::{asn1::BitStringRef, Decode, Error, Reader, SliceReader};

/// `perry_runtime::tls::certificate::SignedBy`.
pub(super) unsafe extern "C" fn signed_by(
    certificate: *const u8,
    certificate_len: usize,
    issuer: *const u8,
    issuer_len: usize,
) -> i32 {
    // SAFETY: the runtime passes two live slices.
    let (certificate, issuer) = unsafe {
        (
            std::slice::from_raw_parts(certificate, certificate_len),
            std::slice::from_raw_parts(issuer, issuer_len),
        )
    };
    verify(certificate, issuer).map_or(-1, i32::from)
}

fn verify(certificate: &[u8], issuer: &[u8]) -> Option<bool> {
    let issuer = rustls::pki_types::CertificateDer::from(issuer);
    let issuer = rustls::server::ParsedCertificate::try_from(&issuer).ok()?;
    let key = issuer.subject_public_key_info();
    let (key_algorithm, key) = SliceReader::new(&key)
        .ok()?
        .sequence(algorithm_and_bits)
        .ok()?;
    let (signed, (algorithm, signature)) = SliceReader::new(certificate)
        .ok()?
        .sequence(|fields| Ok::<_, Error>((fields.tlv_bytes()?, algorithm_and_bits(fields)?)))
        .ok()?;
    let known = rustls::crypto::ring::default_provider().signature_verification_algorithms;
    let mut known = known
        .all
        .iter()
        .filter(|known| {
            known.public_key_alg_id().as_ref() == key_algorithm
                && known.signature_alg_id().as_ref() == algorithm
        })
        .peekable();
    known.peek()?;
    Some(known.any(|known| known.verify_signature(key, signed, signature).is_ok()))
}

/// An AlgorithmIdentifier, without its header as rustls has them, and the BIT
/// STRING after it.
fn algorithm_and_bits<'a>(fields: &mut SliceReader<'a>) -> Result<(&'a [u8], &'a [u8]), Error> {
    let algorithm = x509_cert::der::asn1::AnyRef::decode(fields)?.value();
    Ok((algorithm, BitStringRef::decode(fields)?.raw_bytes()))
}
