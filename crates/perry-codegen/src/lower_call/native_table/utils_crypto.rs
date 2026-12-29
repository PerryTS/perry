use super::*;

pub(super) const UTILS_CRYPTO_ROWS: &[NativeModSig] = &[
    // ========== argon2 ==========
    // Every argument is raw bits: a password is a string or a Buffer, and the
    // binding reads the options object itself.
    NativeModSig {
        module: "argon2",
        has_receiver: false,
        method: "hash",
        class_filter: None,
        runtime: "js_argon2_hash",
        args: &[NA_JSV, NA_JSV],
        ret: NR_GCPTR,
    },
    NativeModSig {
        module: "argon2",
        has_receiver: false,
        method: "verify",
        class_filter: None,
        runtime: "js_argon2_verify",
        args: &[NA_JSV, NA_JSV, NA_JSV],
        ret: NR_GCPTR,
    },
    NativeModSig {
        module: "argon2",
        has_receiver: false,
        method: "needsRehash",
        class_filter: None,
        runtime: "js_argon2_needs_rehash",
        args: &[NA_JSV, NA_JSV],
        ret: NR_F64,
    },
    // ========== bcrypt ==========
    // Password / hash args are `*const StringHeader`, which `NA_STR` extracts
    // with `js_get_string_pointer_unified`. `hash` and `hashSync` take their salt-or-rounds
    // as raw bits (`NA_JSV`) so the binding can tell a salt string from a cost.
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "hash",
        class_filter: None,
        runtime: "js_bcrypt_hash",
        args: &[NA_STR, NA_JSV],
        ret: NR_GCPTR,
    },
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "compare",
        class_filter: None,
        runtime: "js_bcrypt_compare",
        args: &[NA_STR, NA_STR],
        ret: NR_GCPTR,
    },
    // The sync forms return the value itself: a raw `StringHeader` the row
    // boxes (`NR_STR`, null on failure reads as `null`) or a NaN-boxed boolean
    // (`NR_F64`). `genSalt`'s rounds is optional; a missing one arrives as
    // `undefined` and the binding applies node's default of 10.
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "hashSync",
        class_filter: None,
        runtime: "js_bcrypt_hash_sync",
        args: &[NA_STR, NA_JSV],
        ret: NR_STR,
    },
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "compareSync",
        class_filter: None,
        runtime: "js_bcrypt_compare_sync",
        args: &[NA_STR, NA_STR],
        ret: NR_F64,
    },
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "genSalt",
        class_filter: None,
        runtime: "js_bcrypt_gen_salt",
        args: &[NA_F64],
        ret: NR_GCPTR,
    },
    NativeModSig {
        module: "bcrypt",
        has_receiver: false,
        method: "genSaltSync",
        class_filter: None,
        runtime: "js_bcrypt_gen_salt_sync",
        args: &[NA_F64],
        ret: NR_STR,
    },
];
