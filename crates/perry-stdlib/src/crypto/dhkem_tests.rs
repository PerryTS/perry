use super::*;

fn bytes(hex: &str) -> Vec<u8> {
    perry_codec::hex::decode(hex).unwrap()
}

/// What Node 26.12.1 encapsulated: the private key, `ciphertext`, `sharedKey`.
#[test]
fn ec_decapsulate_opens_what_node_encapsulated() {
    for (curve, scalar, enc, shared) in [
        (
            EcdhCurve::P256,
            "a5cdee6969dc11dfbbc939eccae08504b544824396d7340b2a6463fb2b57e5c4",
            "046b609784f169ae2665676ba9d6704bad97aa63979bb4c6f23b28802d078bcf8670c635d6b5d46a\
         07c4a2943ed63ff65ec5c6771afea147857fd41cbaa72d2f57",
            "fcfc580f1786abb496f6160d70639f13e15fb013862340b77262afaaf2b2e2f0",
        ),
        (
            EcdhCurve::P384,
            "4a8307dc8a3a6826f8b8e538a0ce06ee0fdc6f6755ea4f5987f7c289f17acebb13fb25760ba4fc92\
         8a6f06cd091cca16",
            "042233ff12db2b7b3b0edacfc2b57028f24e60ef10b0142446170d3371ffd844db4de8558fa3a80d\
         bfae81be10a88dec6487ed06bcb443f00d01a1d2762205edad906819915f92bbc35955b5cc05a6ab\
         35bfff99f7e65fb399beb337f6a82a3913",
            "3f79c92526597822488206af450f917cfad6a118f415a2f96f5eb87edad398dbe4720fa861dc0de9\
         410467b68a16eea5",
        ),
        (
            EcdhCurve::P521,
            "00960fb3e91ab01c18b602b805a4c224fc6f6af855f3610cfb5ad78331afcf99d04c8a818f13af04\
         bfffb3221d03706964e481a9a155de6530efb230ee440ac0e079",
            "0400e065d30ea073d4176a82993f35c143c647c254b09829882f52ea6acad96da8fd72a9a709648f\
         e2b39feb2ad2996d80c1a31b1deebd7c68113dd56f81d095312ff801fcfcd27af0d36a985069491e\
         b2fbb5747613fa471015da3fa2e2e6b6b1f9c75ebbf9aaa71a64189ba78846ceb3cc1a2683807b8b\
         72b42f824e4d151568d20d8fbf",
            "4867394777b010568aa98228be1d261cccced76538c44343af52ac369dfbe594d88b3f43eaadf109\
         0a214068401714d76e30a235fc50a0b7c033288cee1d4aab",
        ),
    ] {
        let key = EcSigningKey::from_scalar(curve, &bytes(scalar)).unwrap();
        let mut enc = bytes(enc);
        assert_eq!(*ec_decapsulate(&key, &enc).unwrap(), bytes(shared));
        assert!(ec_decapsulate(&key, &enc[1..]).is_none());
        let compressed = PointFormat::Compressed.encode(&enc);
        assert!(ec_decapsulate(&key, &compressed).is_none());
        *enc.last_mut().unwrap() ^= 1;
        assert!(ec_decapsulate(&key, &enc).is_none(), "not on the curve");
    }
}

#[test]
fn ec_encapsulate_and_decapsulate_agree() {
    for curve in [EcdhCurve::P256, EcdhCurve::P384, EcdhCurve::P521] {
        let key = EcSigningKey::generate(curve);
        let (enc, shared) = ec_encapsulate(&key.public_key()).unwrap();
        assert_eq!(ec_decapsulate(&key, &enc), Some(shared));
    }
    let key = EcSigningKey::generate(EcdhCurve::K256);
    assert!(ec_encapsulate(&key.public_key()).is_none());
    assert!(ec_decapsulate(&key, &[4; 65]).is_none());
}

#[test]
fn an_rsa_secret_is_a_number_between_1_and_the_modulus_less_1() {
    // A modulus of 1025 bits leaves seven bits of the first byte unused.
    for bits in [1024, 1025] {
        let key = crate::crypto::rsa_keygen::generate_rsa_key(bits, 65537).unwrap();
        let (ciphertext, shared) = rsa_encapsulate(&RsaPublicKey::from(&key));
        assert_eq!(ciphertext.len(), key.size());
        assert_eq!(rsa_decapsulate(&key, &ciphertext), Some(shared));
        assert!(rsa_decapsulate(&key, &ciphertext[1..]).is_none());

        let modulus = rsa_n(&key);
        let small = |number: u32| RsaBigUint::from(number);
        for (number, taken) in [
            (small(0), false),
            (small(1), false),
            (small(2), true),
            (small(256), true),
            (&modulus - small(2), true),
            (&modulus - small(1), false),
            (modulus.clone(), false),
        ] {
            let digits = number.to_bytes_be();
            let mut bytes = vec![0; key.size() - digits.len()];
            bytes.extend(digits);
            assert_eq!(is_secret_value(&key, &bytes), taken, "{number}");
            assert_eq!(rsa_decapsulate(&key, &bytes).is_some(), taken, "{number}");
        }
    }
}
