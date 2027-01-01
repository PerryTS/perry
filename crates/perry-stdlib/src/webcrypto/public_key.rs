//! `crypto.subtle.getPublicKey(key, keyUsages)`: the public CryptoKey a
//! private CryptoKey implies.
use super::encapsulation::{nth_arg, reject_missing_args, reject_type_error_with_code};
use super::*;

/// The `algorithm.name` of an algorithm whose keys come in pairs; `None` for
/// secret-key algorithms, which have no public half.
pub(super) fn key_pair_algorithm_name(algo: KeyAlgo) -> Option<&'static str> {
    Some(match algo {
        KeyAlgo::RsassaPkcs1 => "RSASSA-PKCS1-v1_5",
        KeyAlgo::RsaOaep => "RSA-OAEP",
        KeyAlgo::RsaPss => "RSA-PSS",
        KeyAlgo::EcdsaP256 | KeyAlgo::EcdsaP384 | KeyAlgo::EcdsaP521 => "ECDSA",
        KeyAlgo::EcdhP256 | KeyAlgo::EcdhP384 | KeyAlgo::EcdhP521 => "ECDH",
        KeyAlgo::Ed25519 => "Ed25519",
        KeyAlgo::Ed448 => "Ed448",
        KeyAlgo::X25519 => "X25519",
        KeyAlgo::X448 => "X448",
        _ => return akp_algorithm_name(algo),
    })
}

/// The uncompressed SEC1 point of an EC private scalar.
pub(super) fn ec_public_point(curve: EcNamedCurve, scalar: &[u8]) -> Option<Vec<u8>> {
    Some(match curve {
        EcNamedCurve::P256 => P256SecretKey::from_slice(scalar)
            .ok()?
            .public_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec(),
        EcNamedCurve::P384 => P384SecretKey::from_slice(scalar)
            .ok()?
            .public_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec(),
        EcNamedCurve::P521 => P521SecretKey::from_slice(scalar)
            .ok()?
            .public_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec(),
    })
}

/// The raw public key of an Ed25519 / Ed448 / X25519 / X448 private key.
pub(super) fn okp_public_bytes(algo: KeyAlgo, private: &[u8]) -> Option<Vec<u8>> {
    Some(match algo {
        KeyAlgo::Ed25519 => {
            let secret: [u8; 32] = private.try_into().ok()?;
            ed25519_dalek::SigningKey::from_bytes(&secret)
                .verifying_key()
                .to_bytes()
                .to_vec()
        }
        KeyAlgo::Ed448 => ed448_goldilocks::SigningKey::try_from(private)
            .ok()?
            .verifying_key()
            .to_bytes()
            .to_vec(),
        KeyAlgo::X25519 => {
            let secret: [u8; 32] = private.try_into().ok()?;
            let secret = x25519_dalek::StaticSecret::from(secret);
            x25519_dalek::PublicKey::from(&secret).to_bytes().to_vec()
        }
        KeyAlgo::X448 => {
            let secret: [u8; 56] = private.try_into().ok()?;
            let secret = x448::StaticSecret::from(secret);
            x448::PublicKey::from(&secret).as_bytes().to_vec()
        }
        _ => return None,
    })
}

/// The public key material, in the encoding a public CryptoKey of `algo`
/// stores, derived from the stored bytes of a private key of `algo`.
pub(super) fn public_key_material(algo: KeyAlgo, private: &[u8]) -> Option<Vec<u8>> {
    match algo {
        KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaOaep | KeyAlgo::RsaPss => {
            let key = RsaPrivateKey::from_pkcs8_der(private).ok()?;
            let der = RsaPublicKey::from(&key).to_public_key_der().ok()?;
            Some(der.as_bytes().to_vec())
        }
        _ if is_akp_key_algo(algo) => {
            let (_, public) = akp_private_seed_and_public_from_der(algo, private)?;
            akp_public_der_from_bytes(algo, &public)
        }
        _ => match ec_curve_for_key_algo(algo) {
            Some(curve) => ec_public_point(curve, private),
            None => okp_public_bytes(algo, private),
        },
    }
}

/// `String(value)`.
pub(super) unsafe fn js_string(bits: u64) -> String {
    string_from_jsvalue(bits).unwrap_or_else(|| {
        let text = perry_runtime::builtins::js_string_coerce(f64::from_bits(bits));
        crate::common::string_from_header(text).unwrap_or_default()
    })
}

/// WebIDL `sequence<KeyUsage>` of the argument messages call `what`: any
/// iterable object whose elements, as strings, are `KeyUsage` values. An error
/// is the message and the code of a TypeError.
pub(super) unsafe fn key_usage_sequence(
    bits: u64,
    what: &str,
) -> Result<u32, (String, &'static str)> {
    let mut usages = 0;
    string_sequence(bits, what, |index, name| {
        let bit = usage_bit(&name).ok_or_else(|| {
            (
                format!("{what}[{index}] '{name}' is not a valid enum value of type KeyUsage."),
                "ERR_INVALID_ARG_VALUE",
            )
        })?;
        usages |= bit;
        Ok(())
    })?;
    Ok(usages)
}

/// WebIDL `sequence<DOMString>` of the value messages call `what`: `each` gets
/// the index and the text of an element before the next one is requested.
pub(super) unsafe fn string_sequence(
    bits: u64,
    what: &str,
    mut each: impl FnMut(usize, String) -> Result<(), (String, &'static str)>,
) -> Result<(), (String, &'static str)> {
    sequence(bits, what, |index, item| {
        if perry_runtime::symbol::js_is_symbol(item) != 0 {
            return Err((
                format!("{what}[{index}] is a Symbol and cannot be converted to a string."),
                "ERR_INVALID_ARG_TYPE",
            ));
        }
        each(index, js_string(item.to_bits()))
    })
}

/// A WebIDL `sequence` of the value messages call `what`: `each` converts an
/// element before the next one is requested.
pub(super) unsafe fn sequence(
    bits: u64,
    what: &str,
    mut each: impl FnMut(usize, f64) -> Result<(), (String, &'static str)>,
) -> Result<(), (String, &'static str)> {
    let value = f64::from_bits(bits);
    let iterator = if JSValue::from_bits(bits).is_pointer() {
        perry_runtime::symbol::iterator_of(value)
    } else {
        None
    };
    let Some(iterator) = iterator else {
        return Err((
            format!("{what} cannot be converted to sequence."),
            "ERR_INVALID_ARG_TYPE",
        ));
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let next = scope.root_nanbox_f64(perry_runtime::array::js_iterator_next_method(
        iterator.get_nanbox_f64(),
    ));
    let mut index = 0;
    loop {
        let mut item = f64::from_bits(JSValue::undefined().bits());
        if perry_runtime::array::js_iterator_step(
            iterator.get_nanbox_f64(),
            next.get_nanbox_f64(),
            &mut item,
        ) != 0
        {
            break;
        }
        each(index, item)?;
        index += 1;
    }
    Ok(())
}

/// The `keyUsages` argument of a `SubtleCrypto` method, its `nth` one.
pub(super) unsafe fn key_usages_argument(
    usages: &perry_runtime::gc::RuntimeHandle<'_>,
    method: &str,
    nth: &str,
) -> Result<u32, *mut Promise> {
    let what = format!("Failed to execute '{method}' on 'SubtleCrypto': {nth} argument");
    // A throw runs no destructor on its way: it ends here, below what this
    // function and the caller own.
    let converted = perry_runtime::exception::catch_js_throw(|| {
        key_usage_sequence(usages.get_nanbox_u64(), &what)
    });
    match converted {
        Ok(usages) => usages.map_err(|(message, code)| reject_type_error_with_code(&message, code)),
        Err(error) => Err(perry_runtime::js_promise_rejected(error)),
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_webcrypto_get_public_key(
    args_ptr: *const f64,
    args_len: usize,
) -> *mut Promise {
    if args_len < 2 {
        return reject_missing_args("getPublicKey", 2, args_len);
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(nth_arg(args_ptr, args_len, 0));
    let usages_bits = nth_arg(args_ptr, args_len, 1).to_bits();
    let Some(mat) = lookup_crypto_key(strip_ptr(key.get_nanbox_u64())) else {
        return reject_type_error_with_code(
            "Failed to execute 'getPublicKey' on 'SubtleCrypto': 1st argument is not of type CryptoKey.",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    // The usages' iterator can run program code.
    let what = "Failed to execute 'getPublicKey' on 'SubtleCrypto': 2nd argument";
    let requested = match key_usage_sequence(usages_bits, what) {
        Ok(usages) => usages,
        Err((message, code)) => return reject_type_error_with_code(&message, code),
    };
    match mat.kind {
        KeyKind::Private => {}
        KeyKind::Secret => {
            return reject_with_dom_exception("NotSupportedError", "key must be a private key");
        }
        KeyKind::Public => {
            return reject_with_dom_exception("InvalidAccessError", "key must be a private key");
        }
    }
    let Some(name) = key_pair_algorithm_name(mat.algo) else {
        return reject_with_dom_exception("NotSupportedError", "key must be a private key");
    };
    if requested & !supported_usages(mat.algo, KeyKind::Public) != 0 {
        return reject_with_dom_exception(
            "SyntaxError",
            &format!("Unsupported key usage for {name} key"),
        );
    }
    let private = crypto_key_bytes(key.get_nanbox_u64());
    let Some(public) = public_key_material(mat.algo, &private) else {
        return reject_with_dom_exception("OperationError", "The operation failed");
    };
    let key = make_crypto_key(
        public,
        CryptoKeyMaterial::new(mat.algo, mat.hash, KeyKind::Public, true, requested),
    );
    resolve_with_bits(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private key Node 26.12.1 generated per algorithm, in the encoding a
    /// Perry private CryptoKey stores, and the SHA-256 of the public key Node
    /// exported for it (SPKI for RSA and AKP keys, raw otherwise).
    const NODE_KEY_PAIRS: &[(KeyAlgo, &str, &str)] = &[
        (
            KeyAlgo::RsaPss,
            "30820154020100300d06092a864886f70d01010105000482013e3082013a02010002410097ddfc64079fc44dcc3ad99ed3b9860131a37732e41a279ebc5c22a033331a83bc68e20541c6e18c0e5312f89a32ea7b7903f0b372ab6085ff959e94792ecdf702030100010240439551557ea315ebfd400f4a843462b33350e8a1e82acf88ef901d04a7e44d1eb576a14a3560198197f8ad38022dea6144354d7e5b444461245aeb18493040f9022100c9bc71e6756dd274d43ba699ad754b643214f927b8f9938c90aed17dddf58c93022100c0b78fb8a35f02dffc29b01c5345e5f385446dc1e0737dc52369cdb3715bbb8d02204735424b23b6212c65e1ac5be0735faa3d5753df2696c9f33afaca2d9094650b022078be4980d07305d51a237060bed7cb7420ea37ae42177a145ad4be79902b7e3d022100bcd0db80663f022eb86d6283a7d0202fb8a3ff7c5227cf388f7bf04a2fd0404b",
            "ad1bd7a678aac33a829a116cd7496982ce6a048c8e23bf6f1feb428aeb2ccd81",
        ),
        (
            KeyAlgo::EcdsaP256,
            "353623f934298dc26f3ac25c1a5fae267fd70dce9854d8cd35fb773953ec03f4",
            "976381b3c8548650aab57dc213b5df8ad69ece8fadfd333f037a51f4260095c8",
        ),
        (
            KeyAlgo::EcdhP384,
            "1674a38a328fb86cb364e11a103ed2624b646bbe17c3fb53872700d45ffa72f44dcc52b89687c53e5904acbc22fcbd18",
            "7dceb5a92ab6403d55c11b38734e1f42ea2cbfbc928a72d63068d716d6d166eb",
        ),
        (
            KeyAlgo::EcdsaP521,
            "01f9dbe6d7aef437066ad21d55459d199eb6b4747019b10f35bf379f06dc88a94bf18b6e4cbf4af3040c70c53b079a48f6fae54141b982545b1c5c7e3d60b217fbbb",
            "a28aaab881ea445de4fd8915a8c8d5c5378fa33b34eece9ea164b25126237017",
        ),
        (
            KeyAlgo::Ed25519,
            "fcdee96ca5484aae11dab9f6ab80125d99265a5860b3df841a6be7c08ac1de0c",
            "67d11170229877341463478db71b284298eb1c19b419d7d14e28d6cd079caa57",
        ),
        (
            KeyAlgo::Ed448,
            "baf47459ab992f3cf9badfad65b77e36a1004430f6359052147650a129b418d91db512fb30dc991011d30f1833b95ef031fea5df9eca0ae4e7",
            "7b4e5e1a519cb4c153cc662df33af94ba2d43925f656d6c5eb98734141e92f4b",
        ),
        (
            KeyAlgo::X25519,
            "883b2e6db4b5682c0f1136900ce7c0e3ff6121f27d53a2f52b7fd8b168b8e34f",
            "9958bc57db49441c246e1c3065add9055519207d71bed9ed0eb6a446aaf1328c",
        ),
        (
            KeyAlgo::X448,
            "b466068dbc51287b9ec68fee4bad0e48c947bfa77cdc1277f1757a46ab074446114ba58958d7e25661bd7ac29a8d7616e7a60dcc35dcc4a3",
            "a49046d6551b6378a7daa42f87cc72837acaaba71f4032a4a782e1f94f4caad0",
        ),
        (
            KeyAlgo::MlDsa44,
            "3034020100300b060960864801650304031104228020e21b428ecc3489ff7d92be6c3c0aaff32ef95115b7bb4994e12b86a4835ce66c",
            "1d5187cd62ea9ebfbace67a66edb8c3fa5310edd4cb2fc74e2146517d06c971b",
        ),
        (
            KeyAlgo::MlKem512,
            "3054020100300b0609608648016503040401044280402608653074e55802fbd7dc0b4ed243d1eb8c73716ebaa7ce40673e551a1a88e9600148f4e0e2c43eed8556352a5c4e89353e355b8336a179bfd7a5b120f54791",
            "b3b92cd9df15f9f23fe6f2d53f0b7ce215abfd66e7288bce31c6f5f782f4c445",
        ),
    ];

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn public_key_material_matches_node_for_each_key_pair_algorithm() {
        for &(algo, private, public_sha256) in NODE_KEY_PAIRS {
            let public = public_key_material(algo, &hex(private))
                .unwrap_or_else(|| panic!("{algo:?}: no public key derived"));
            let digest: String = Sha256::digest(&public)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(digest, public_sha256, "{algo:?}");
        }
    }

    extern "C" fn throwing_iterator(
        _closure: *const perry_runtime::closure::ClosureHeader,
        _this: perry_runtime::JsThis,
    ) -> f64 {
        perry_runtime::exception::throw_open(7.0)
    }

    /// The caller's own allocations are dropped, and the promise is rejected
    /// with what the iterator threw.
    #[test]
    fn a_throwing_usages_iterator_skips_no_destructor_of_the_caller() {
        struct Owned<'a>(&'a std::cell::Cell<bool>);
        impl Drop for Owned<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        crate::test_runtime::initialize();
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let pointer = |address: *const u8| f64::from_bits(JSValue::pointer(address).bits());
        let usages = scope.root_nanbox_f64(pointer(js_object_alloc(0, 0) as *const u8));
        let method = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(throwing_iterator, 0),
            0,
        );
        let symbol = perry_runtime::symbol::well_known_symbol("iterator");
        let dropped = std::cell::Cell::new(false);
        let promise = unsafe {
            perry_runtime::symbol::js_object_set_symbol_property(
                usages.get_nanbox_f64(),
                pointer(symbol as *const u8),
                pointer(method as *const u8),
            );
            rejecting(|| {
                let _owned = Owned(&dropped);
                key_usages_argument(&usages, "unwrapKey", "7th").expect_err("the iterator throws")
            })
        };
        assert!(dropped.get());
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
        assert_eq!(perry_runtime::promise::js_promise_reason(promise), 7.0);
    }

    #[test]
    fn secret_key_algorithms_have_no_public_key() {
        assert_eq!(key_pair_algorithm_name(KeyAlgo::Hmac), None);
        assert_eq!(public_key_material(KeyAlgo::AesGcm, &[0; 16]), None);
    }
}
