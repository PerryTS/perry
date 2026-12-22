use super::*;

use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I64};

/// `crypto.createSign(alg)` / legacy `crypto.Sign(alg)` and
/// `crypto.createVerify(alg)` / legacy `crypto.Verify(alg)` streaming
/// RSA signature handles.
pub(crate) fn arm_crypto_create_sign_verify_legacy(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    if args.is_empty() {
        return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    }
    let property = if let Expr::PropertyGet { property, .. } = callee {
        property.as_str()
    } else {
        unreachable!()
    };
    let alg_box = lower_expr(ctx, &args[0])?;
    let blk = ctx.block();
    let alg_handle = unbox_ffi_str_arg(blk, &alg_box);
    let fname = if property == "createSign" || property == "Sign" {
        "js_crypto_create_sign"
    } else {
        "js_crypto_create_verify"
    };
    Ok(blk.call(DOUBLE, fname, &[(I64, &alg_handle)]))
}

/// `crypto.createECDH(curve)` — Node-compatible ECDH handle.
pub(crate) fn arm_crypto_create_ecdh(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    let curve = match args.first() {
        Some(curve) => lower_expr(ctx, curve)?,
        None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
    };
    Ok(ctx
        .block()
        .call(DOUBLE, "js_crypto_create_ecdh", &[(DOUBLE, &curve)]))
}

/// `crypto.createDiffieHellman(...)` and related DH constructors/getters.
pub(crate) fn arm_crypto_diffie_hellman_ctor(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    let property = if let Expr::PropertyGet { property, .. } = callee {
        property.as_str()
    } else {
        unreachable!()
    };
    let (arg_values, arg_group) =
        crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(4)])?;
    if property == "getDiffieHellman"
        || property == "createDiffieHellmanGroup"
        || property == "DiffieHellmanGroup"
    {
        let group = arg_values
            .first()
            .cloned()
            .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
        let blk = ctx.block();
        let result = blk.call(DOUBLE, "js_crypto_get_diffie_hellman", &[(DOUBLE, &group)]);
        arg_group.release(ctx);
        return Ok(result);
    }
    let first = arg_values
        .first()
        .cloned()
        .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    let second = arg_values
        .get(1)
        .cloned()
        .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    let third = arg_values
        .get(2)
        .cloned()
        .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    let fourth = arg_values
        .get(3)
        .cloned()
        .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    let blk = ctx.block();
    let result = blk.call(
        DOUBLE,
        "js_crypto_create_diffie_hellman",
        &[
            (DOUBLE, &first),
            (DOUBLE, &second),
            (DOUBLE, &third),
            (DOUBLE, &fourth),
        ],
    );
    arg_group.release(ctx);
    Ok(result)
}

/// `createPrivateKey(pem)` / `createPublicKey(pem)` PEM surrogate path.
pub(crate) fn arm_crypto_create_key(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    if args.is_empty() {
        return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    }
    let property = if let Expr::PropertyGet { property, .. } = callee {
        property.as_str()
    } else {
        unreachable!()
    };
    let key_box = lower_expr(ctx, &args[0])?;
    let blk = ctx.block();
    let fname = if property == "createPrivateKey" {
        "js_crypto_create_private_key_value"
    } else {
        "js_crypto_create_public_key_value"
    };
    let pem = blk.call(I64, fname, &[(DOUBLE, &key_box)]);
    Ok(nanbox_string_inline(blk, &pem))
}

/// `crypto.generateKeyPair(type, options, callback)` — callback form.
pub(crate) fn arm_crypto_generate_key_pair_async(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    let (arg_values, arg_group) =
        crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(3)])?;
    let alg_box = arg_values[0].clone();
    let options = arg_values[1].clone();
    let callback = arg_values[2].clone();
    let blk = ctx.block();
    let alg_handle = unbox_ffi_str_arg(blk, &alg_box);
    let result = blk.call(
        DOUBLE,
        "js_crypto_generate_key_pair_async",
        &[(I64, &alg_handle), (DOUBLE, &options), (DOUBLE, &callback)],
    );
    arg_group.release(ctx);
    Ok(result)
}

/// `crypto.generateKeyPairSync("rsa"|"ec"|"ed25519"|"x25519"|"ml-kem-*"|
/// "ml-dsa-*", options)` —
/// returns a plain object with `publicKey`/`privateKey` PEM strings.
pub(crate) fn arm_crypto_generate_key_pair_sync_alg(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    // A type that is not one of the literals below (an ML-KEM / ML-DSA
    // parameter set, or a value only known at run time) goes to the one
    // runtime entry keyed by the type string.
    let literal_fast_path = match args.first() {
        Some(Expr::String(alg)) => matches!(alg.as_str(), "rsa" | "ec" | "ed25519" | "x25519"),
        None => true,
        Some(_) => false,
    };
    if !literal_fast_path {
        let (arg_values, arg_group) =
            crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
        let options = arg_values
            .get(1)
            .cloned()
            .unwrap_or_else(|| double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
        let blk = ctx.block();
        let alg_handle = unbox_ffi_str_arg(blk, &arg_values[0]);
        let pair = blk.call(
            I64,
            "js_crypto_generate_key_pair_sync_named",
            &[(I64, &alg_handle), (DOUBLE, &options)],
        );
        let result = nanbox_pointer_inline(blk, &pair);
        arg_group.release(ctx);
        return Ok(result);
    }
    let options = if let Some(arg) = args.get(1) {
        lower_expr(ctx, arg)?
    } else {
        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    };
    let blk = ctx.block();
    let fname = match args.first() {
        Some(Expr::String(alg)) if alg == "ec" => "js_crypto_generate_key_pair_sync_ec_p256",
        Some(Expr::String(alg)) if alg == "ed25519" => "js_crypto_generate_key_pair_sync_ed25519",
        Some(Expr::String(alg)) if alg == "x25519" => "js_crypto_generate_key_pair_sync_x25519",
        _ => "js_crypto_generate_key_pair_sync_rsa",
    };
    let pair = blk.call(I64, fname, &[(DOUBLE, &options)]);
    Ok(nanbox_pointer_inline(blk, &pair))
}

/// `crypto.diffieHellman(options[, callback])` — stateless DH.
pub(crate) fn arm_crypto_diffie_hellman_stateless(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    let (mut values, arg_group) =
        crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
    values.resize_with(2, || {
        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    });
    let result = ctx.block().call(
        DOUBLE,
        "js_crypto_diffie_hellman",
        &[(DOUBLE, &values[0]), (DOUBLE, &values[1])],
    );
    arg_group.release(ctx);
    Ok(result)
}

/// `crypto.encapsulate(publicKey[, callback])` — X25519 KEM.
pub(crate) fn arm_crypto_encapsulate(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    if args.is_empty() {
        return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    }
    // #11789 sweep: the key is held across the callback's evaluation.
    let (arg_values, arg_group) =
        crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
    let key = arg_values[0].clone();
    let result = if let Some(callback) = arg_values.get(1) {
        let blk = ctx.block();
        blk.call(
            DOUBLE,
            "js_crypto_encapsulate_async",
            &[(DOUBLE, &key), (DOUBLE, callback)],
        )
    } else {
        let blk = ctx.block();
        let result = blk.call(I64, "js_crypto_encapsulate", &[(DOUBLE, &key)]);
        nanbox_pointer_inline(blk, &result)
    };
    arg_group.release(ctx);
    Ok(result)
}

/// `crypto.decapsulate(privateKey, ciphertext[, callback])` — X25519.
pub(crate) fn arm_crypto_decapsulate(
    ctx: &mut FnCtx<'_>,
    _callee: &Expr,
    args: &[Expr],
) -> Result<String> {
    if args.len() < 2 {
        return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    }
    // #11789 sweep: each argument is held across the ones after it.
    let (arg_values, arg_group) =
        crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(3)])?;
    let key = arg_values[0].clone();
    let ciphertext = arg_values[1].clone();
    let result = if let Some(callback) = arg_values.get(2) {
        let blk = ctx.block();
        blk.call(
            DOUBLE,
            "js_crypto_decapsulate_async",
            &[(DOUBLE, &key), (DOUBLE, &ciphertext), (DOUBLE, callback)],
        )
    } else {
        let blk = ctx.block();
        let shared = blk.call(
            I64,
            "js_crypto_decapsulate",
            &[(DOUBLE, &key), (DOUBLE, &ciphertext)],
        );
        nanbox_pointer_inline(blk, &shared)
    };
    arg_group.release(ctx);
    Ok(result)
}
