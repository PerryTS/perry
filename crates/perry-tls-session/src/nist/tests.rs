use super::*;

/// The message, the keys and the signatures come from OpenSSL.
const MESSAGE: &[u8] = b"signed by OpenSSL";
const P256_KEY: &str = "04c0448c3a57364ed8246da3b73a3e385a2086215ec1cd0addcf2df5b0d07ca258ea228a57c1af27ce5dc3e80fbf24adc786824c6b873c788b6e80808e37715639";
const P384_KEY: &str = "042e059033abc7b5f81706232abfcfd3440b5d505d515eec91071b981c99c9887d979ab077b4b70aed42eb31b040a69b39b2f9c7f6846f7022a789091b0431896325fb623c7d0a2a95a4101c00ee2838da7dc62b9285078ca7bf686d46e1ee7489";
const P521_KEY: &str = "0401d063305af6ac24d2c8f75902cf600a4b9a1f665a649c4c77b91613d14cd7f683c9fa764c56675a462041d03b79f27e51300aa92c38114bd0d36073695bb112cac601e174f2343236c899fc7c0246a79d78c19873c15bb15ded271d308b41d4993cc91ab4638c9cb7d41ed7e29661333bbed7bd539abf1e1b712639ce6492bf65b07cfb";

fn bytes(hex: &str) -> Vec<u8> {
    let pairs = (0..hex.len()).step_by(2);
    pairs
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn only_the_signature_of_the_message_with_the_key_verifies() {
    let cases = [
        (
            P256_SHA512,
            P256_KEY,
            "3045022100dea0fffd786c8ab7274ed4ef5a60eb1866d21268856dc1b8d4588da694d247850220292f94affebb3726c8391451d0896de16bf7736c349db996ddcfc84da299ad6f",
        ),
        (
            P384_SHA512,
            P384_KEY,
            "3065023100dfaf04042fd6e4d84f127e2b36f179a40d50910b16262fd16719a98f9076f6ec6b15e074cbc47943989661465184e79b02304b3b6a3c04cb623abf473ce17f1fe9a497990a3221fb2033b3d35d0981744662845d2ce8082cadab4c36c6ea34e6f226",
        ),
        (
            P521_SHA256,
            P521_KEY,
            "30818702416f9763152d2cbe3453c751bac6ddefb20c20742df205b202ee2c63d4346008eab276e73d9f9f5ec20d2d05d49a3d0620fe4f136b1ca940044284fd7f028edc2dd50242009ce7dc6109fd2eba725a331486fe1ce3a25ad06600b3d45811b41cce41714c5478a47414925fc2223658d4dcace51291659468622decedaf94568eeed2fa43107f",
        ),
        (
            P521_SHA384,
            P521_KEY,
            "308188024200b44fe562e17542d491a757b7cb37bc02fcedd8758ff56ae84748943f0f1bd46588d2c615841d3aa782759f76470b3e83b43318001fd2883c49e75cd55c078cb9d3024201e04eb5825fdb1b430e6bf1160cf0e350f6820c65bbb73536909e826e4f666a3d764db46271c99032c81852fff1ceb257d8358c81d5fb138e3bf8cd0d6ade88d5e1",
        ),
        (
            P521_SHA512,
            P521_KEY,
            "30818702412bd59f6dd7154c78781e893bc675c9f09358af9a1d753cab4a3b9f1f7b6d61f9b7f701df9929a91709e6fb64b64961f61dd21981c37971c3fec55dbc99450aed4f0242019bde66082a880a3b9e783bc145a1aa0926db7f9f2b3aa275d0d90dc5782f0832514e2573597f8cad3d5dc9d2296203cb07aac23939a29176dd226e771ed0e22013",
        ),
    ];
    for (algorithm, key, signature) in cases {
        let (key, signature) = (bytes(key), bytes(signature));
        let verify = |key: &[u8], message: &[u8], signature: &[u8]| {
            algorithm.verify_signature(key, message, signature).is_ok()
        };
        assert!(verify(&key, MESSAGE, &signature), "{algorithm:?}");
        assert!(!verify(&key, b"another message", &signature));
        for at in 0..signature.len() {
            let mut wrong = signature.clone();
            wrong[at] ^= 1;
            assert!(!verify(&key, MESSAGE, &wrong), "{algorithm:?} byte {at}");
        }
        let mut wrong = key.clone();
        *wrong.last_mut().unwrap() ^= 1;
        assert!(!verify(&wrong, MESSAGE, &signature));
        assert!(!verify(&key[1..], MESSAGE, &signature));
        // Zero is no signature of anything.
        assert!(!verify(&key, MESSAGE, &[0x30, 6, 2, 1, 0, 2, 1, 0]));
    }
}

/// A signature with another hash is not taken for one with this hash.
#[test]
fn the_hash_belongs_to_the_algorithm() {
    let signature = bytes(
        "30818702416f9763152d2cbe3453c751bac6ddefb20c20742df205b202ee2c63d4346008eab276e73d9f9f5ec20d2d05d49a3d0620fe4f136b1ca940044284fd7f028edc2dd50242009ce7dc6109fd2eba725a331486fe1ce3a25ad06600b3d45811b41cce41714c5478a47414925fc2223658d4dcace51291659468622decedaf94568eeed2fa43107f",
    );
    for algorithm in [P521_SHA384, P521_SHA512] {
        assert!(
            algorithm
                .verify_signature(&bytes(P521_KEY), MESSAGE, &signature)
                .is_err()
        );
    }
}
