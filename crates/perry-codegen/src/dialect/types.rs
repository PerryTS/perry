//! Type and constant parsing for the in-process LLVM dialect reader.
//!
//! Split out of `dialect/mod.rs` for the 2000-line cap. These four functions
//! are the reader's grammar for LLVM *types* — every instruction parser funnels
//! its operands through `ty_and_val` and its type tokens through `basic_type`,
//! which is why #7982's `ptr addrspace(N)` support had to land in BOTH of them:
//! teaching only the type position moves the failure to the next shape.

use anyhow::{anyhow, bail, Result};
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::{BasicType, BasicTypeEnum, FunctionType, IntType, VectorType};
use inkwell::values::BasicValueEnum;
use inkwell::AddressSpace;

use super::{rmatch_paren, split_top_level, unquote};

/// `"i64 %r5"` -> `("i64", "%r5")`, honoring types with spaces (`[4 x i8]`,
/// `<4 x i32>`) and bracketed values (`<4 x i32> <i32 0, i32 1, ...>`): the
/// TYPE is parsed greedily from the left (balanced brackets, then trailing
/// `*`s), the remainder is the value.
pub(super) fn ty_and_val(s: &str) -> Result<(&str, &str)> {
    let s = s.trim();
    let bytes = s.as_bytes();
    let ty_end = if bytes[0] == b'[' || bytes[0] == b'<' || bytes[0] == b'{' {
        let (open, close) = match bytes[0] {
            b'[' => (b'[', b']'),
            b'<' => (b'<', b'>'),
            _ => (b'{', b'}'),
        };
        let mut depth = 0usize;
        let mut end = 0usize;
        for (i, &c) in bytes.iter().enumerate() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    end = i + 1;
                    break;
                }
            }
        }
        if end == 0 {
            bail!("unbalanced type brackets in `{s}`");
        }
        // Trailing pointer stars (pre-opaque spellings).
        while end < bytes.len() && bytes[end] == b'*' {
            end += 1;
        }
        end
    } else {
        s.find(' ')
            .ok_or_else(|| anyhow!("expected `type value`, got `{s}`"))?
    };
    // `ptr addrspace(N) V` — the qualifier belongs to the TYPE, but it sits
    // after a space, so the naive split hands back type `ptr` and value
    // `addrspace(1) null` (#7982). Reach past the closing paren.
    let ty_end = match s[ty_end..].trim_start().starts_with("addrspace(") {
        true => {
            ty_end
                + s[ty_end..]
                    .find(')')
                    .ok_or_else(|| anyhow!("unterminated addrspace in `{s}`"))?
                + 1
        }
        false => ty_end,
    };
    Ok((s[..ty_end].trim(), s[ty_end..].trim()))
}

pub(super) fn strip_label(s: &str) -> Result<&str> {
    s.trim()
        .strip_prefix("label %")
        .map(str::trim)
        .ok_or_else(|| anyhow!("expected `label %...`, got `{s}`"))
}

pub(super) fn basic_type<'ctx>(ctx: &'ctx Context, tok: &str) -> Result<BasicTypeEnum<'ctx>> {
    let tok = tok.trim();
    Ok(match tok {
        "double" => ctx.f64_type().into(),
        "float" => ctx.f32_type().into(),
        "i64" => ctx.i64_type().into(),
        "i32" => ctx.i32_type().into(),
        "i16" => ctx.i16_type().into(),
        "i8" => ctx.i8_type().into(),
        "i1" => ctx.bool_type().into(),
        "i128" => ctx.i128_type().into(),
        "ptr" => ctx.ptr_type(AddressSpace::default()).into(),
        _ => {
            // `ptr addrspace(N)` — RS4GC names GC-managed pointers in address
            // space 1, so this is not an exotic corner: today's codegen emits
            // it 497 times in the spike module alone. It arrives in BOTH type
            // position (`alloca ptr addrspace(1)`, `... to ptr addrspace(1)`)
            // and operand position (`store ptr addrspace(1) null, ptr %r`),
            // which is why `ty_and_val` had to learn it too — teaching only
            // this function moves the failure to the next shape rather than
            // fixing it (#7982).
            if let Some(rest) = tok.strip_prefix("ptr") {
                if rest.starts_with(char::is_whitespace) {
                    if let Some(n) = rest
                        .trim_start()
                        .strip_prefix("addrspace(")
                        .and_then(|r| r.strip_suffix(')'))
                    {
                        let n: u16 = n
                            .trim()
                            .parse()
                            .map_err(|_| anyhow!("bad address space in `{tok}`"))?;
                        return Ok(ctx.ptr_type(AddressSpace::from(n)).into());
                    }
                }
            }
            // `[N x T]`
            if let Some(body) = tok.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
                let (n, elem) = body
                    .split_once(" x ")
                    .ok_or_else(|| anyhow!("bad array type `{tok}`"))?;
                let n: u32 = n.trim().parse()?;
                let elem_ty = basic_type(ctx, elem)?;
                return Ok(elem_ty.array_type(n).into());
            }
            // `<N x T>` (SIMD in expr/channel.rs)
            if let Some(body) = tok.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
                let (n, elem) = body
                    .split_once(" x ")
                    .ok_or_else(|| anyhow!("bad vector type `{tok}`"))?;
                let n: u32 = n.trim().parse()?;
                return Ok(match basic_type(ctx, elem)? {
                    BasicTypeEnum::IntType(t) => t.vec_type(n).into(),
                    BasicTypeEnum::FloatType(t) => t.vec_type(n).into(),
                    BasicTypeEnum::PointerType(t) => t.vec_type(n).into(),
                    other => bail!("unsupported vector element {other:?}"),
                });
            }
            // Pre-opaque pointer spellings (`i8*`, `double**`, `(sig)*`) all
            // collapse to `ptr` under LLVM 15+ semantics.
            if tok.ends_with('*') {
                return Ok(ctx.ptr_type(AddressSpace::default()).into());
            }
            bail!("unknown type `{tok}`")
        }
    })
}

pub(super) fn fn_type_of<'ctx>(
    ctx: &'ctx Context,
    ret_tok: &str,
    params: &[inkwell::types::BasicMetadataTypeEnum<'ctx>],
) -> Result<FunctionType<'ctx>> {
    Ok(match ret_tok {
        "void" => ctx.void_type().fn_type(params, false),
        _ => basic_type(ctx, ret_tok)?.fn_type(params, false),
    })
}

/// Function type for an indirect call site. `sig_str` is either just the
/// return type (`double`) or `RET (T1, T2, ...)`; when only the return type
/// is present the parameter types are taken from the argument list.
pub(super) fn indirect_fn_type<'ctx>(
    ctx: &'ctx Context,
    sig_str: &str,
    arg_types: &[inkwell::types::BasicMetadataTypeEnum<'ctx>],
) -> Result<FunctionType<'ctx>> {
    let sig_str = sig_str.trim();
    if let Some(open) = sig_str.find('(') {
        let ret_tok = sig_str[..open].trim();
        let close = rmatch_paren(sig_str, open)?;
        let params_str = &sig_str[open + 1..close];
        let mut params: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        let mut varargs = false;
        for p in split_top_level(params_str) {
            if p.trim() == "..." {
                varargs = true;
                continue;
            }
            params.push(basic_type(ctx, p.trim())?.into());
        }
        Ok(match ret_tok {
            "void" => ctx.void_type().fn_type(&params, varargs),
            _ => basic_type(ctx, ret_tok)?.fn_type(&params, varargs),
        })
    } else {
        fn_type_of(ctx, sig_str, arg_types)
    }
}

/// An alias defined in this unit (a layout descriptor's `_id` word): a global
/// symbol, but inkwell's lookups return only variables and functions. Units
/// that do not define it declare it as an external global instead.
fn named_global_alias<'ctx>(
    module: &Module<'ctx>,
    name: &str,
) -> Option<inkwell::values::PointerValue<'ctx>> {
    // SAFETY: the module is live for 'ctx, and LLVM returns null when it has
    // no alias of this name; a non-null result is that alias, a pointer value.
    unsafe {
        let raw = llvm_sys::core::LLVMGetNamedGlobalAlias(
            module.as_mut_ptr(),
            name.as_ptr().cast(),
            name.len(),
        );
        (!raw.is_null()).then(|| inkwell::values::PointerValue::new(raw))
    }
}

pub(super) fn constant<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    ty: BasicTypeEnum<'ctx>,
    tok: &str,
) -> Result<BasicValueEnum<'ctx>> {
    if let Some(g) = tok.strip_prefix('@') {
        let name = unquote(g);
        if let Some(f) = module.get_function(&name) {
            return Ok(f.as_global_value().as_pointer_value().into());
        }
        if let Some(gv) = module.get_global(&name) {
            return Ok(gv.as_pointer_value().into());
        }
        if let Some(alias) = named_global_alias(module, &name) {
            return Ok(alias.into());
        }
        bail!("reference to unknown global @{name}");
    }
    // LLVM constant expressions can appear anywhere an ordinary constant is
    // accepted. Perry emits this exact form when a non-entry module passes its
    // `__init_body` function pointer through the integer-valued runtime ABI:
    //
    //   call void @js_run_module_init_catching(
    //       i64 ptrtoint (ptr @module__init_body to i64))
    //
    // The text backend has always delegated this to LLVM's assembler. The
    // in-process reader used to feed the whole expression to `i128::parse`, so
    // only split native codegen units failed, late in a large build, with
    // `bad integer ptrtoint (...)`. Materialize the relocatable constant with
    // LLVM's constant API; using a runtime instruction would be invalid here
    // because this is an operand constant, not an SSA definition.
    if let Some(body) = tok
        .strip_prefix("ptrtoint (")
        .and_then(|body| body.strip_suffix(')'))
    {
        let (source, destination) = body
            .rsplit_once(" to ")
            .ok_or_else(|| anyhow!("bad ptrtoint constant `{tok}`"))?;
        let (source_ty, source_value) = ty_and_val(source)?;
        let source_ty = basic_type(ctx, source_ty)?;
        if !source_ty.is_pointer_type() {
            bail!("ptrtoint source is not a pointer in `{tok}`");
        }
        let destination_ty = basic_type(ctx, destination.trim())?;
        let BasicTypeEnum::IntType(destination_ty) = destination_ty else {
            bail!("ptrtoint destination is not an integer in `{tok}`");
        };
        let BasicTypeEnum::IntType(expected_ty) = ty else {
            bail!("ptrtoint constant used as non-integer {ty:?}");
        };
        if destination_ty != expected_ty {
            bail!(
                "ptrtoint destination type {} disagrees with operand type {}",
                destination_ty.print_to_string(),
                expected_ty.print_to_string()
            );
        }
        let source = constant(ctx, module, source_ty, source_value)?.into_pointer_value();
        return Ok(source.const_to_int(destination_ty).into());
    }
    // An integer `add` over constants. On targets whose static data cannot
    // carry a tagged pointer relocation (Apple, wasm), module init stores an
    // image list cell's NaN-boxed handle as one operand
    // (`string_pool::class_keys_cell_value`):
    //
    //   store i64 add (i64 ptrtoint (ptr getelementptr (i8, ptr @perry_seed_list_…,
    //       i64 8) to i64), i64 9222527611924643840), ptr @perry_class_keys_…
    //
    // Both operands recurse through `constant`, so the relocatable address is
    // built exactly as the `ptrtoint` branch builds it.
    if let Some(body) = tok
        .strip_prefix("add (")
        .and_then(|body| body.strip_suffix(')'))
    {
        let BasicTypeEnum::IntType(expected_ty) = ty else {
            bail!("add constant used as non-integer {ty:?}");
        };
        let parts = split_top_level(body);
        let [lhs, rhs] = parts.as_slice() else {
            bail!("bad add constant `{tok}`");
        };
        let mut operands = Vec::with_capacity(2);
        for part in [lhs, rhs] {
            let (operand_ty, operand) = ty_and_val(part)?;
            if basic_type(ctx, operand_ty)? != ty {
                bail!(
                    "add operand type {operand_ty} disagrees with operand type {} in `{tok}`",
                    expected_ty.print_to_string()
                );
            }
            operands.push(constant(ctx, module, ty, operand)?.into_int_value());
        }
        return Ok(operands[0].const_add(operands[1]).into());
    }
    // The inverse cast. A Windows x64 executable reads its TLS array through
    // the TEB (`expr/agent_ptr.rs`), a load from a fixed `gs` offset:
    //
    //   load ptr, ptr addrspace(256) inttoptr (i64 88 to ptr addrspace(256))
    //
    // Without this branch the reader refused that operand, so a split Windows
    // module whose later unit reads the agent block failed with "cannot
    // materialize `inttoptr` as PointerType".
    if let Some(body) = tok
        .strip_prefix("inttoptr (")
        .and_then(|body| body.strip_suffix(')'))
    {
        let (source, destination) = body
            .rsplit_once(" to ")
            .ok_or_else(|| anyhow!("bad inttoptr constant `{tok}`"))?;
        let (source_ty, source_value) = ty_and_val(source)?;
        let BasicTypeEnum::IntType(source_ty) = basic_type(ctx, source_ty)? else {
            bail!("inttoptr source is not an integer in `{tok}`");
        };
        let BasicTypeEnum::PointerType(destination_ty) = basic_type(ctx, destination.trim())?
        else {
            bail!("inttoptr destination is not a pointer in `{tok}`");
        };
        if BasicTypeEnum::PointerType(destination_ty) != ty {
            bail!(
                "inttoptr destination type {} disagrees with operand type {}",
                destination_ty.print_to_string(),
                ty.print_to_string()
            );
        }
        let source = constant(ctx, module, source_ty.into(), source_value)?.into_int_value();
        return Ok(source.const_to_pointer(destination_ty).into());
    }
    // An address inside a global is a constant too. An executable's string
    // literal is an image-resident object, and its address is
    // `getelementptr (i8, ptr @perry_image_literal_…, i64 8)` (past the GC
    // header; `string_pool::image::pointer`). The literal-aware concat chain
    // (`lower_string_concat::chain_literal_part`) passes the text's address,
    // 20 bytes further, through the integer ABI:
    //
    //   store i64 ptrtoint (ptr getelementptr (i8,
    //       ptr getelementptr (i8, ptr @perry_image_literal_…, i64 8),
    //       i64 20) to i64), ptr %slot
    //
    // The ptrtoint branch above hands its source here, so every consumer
    // (call argument, store, phi) reads the same form. The base recurses, so
    // a GEP over a GEP folds the way LLVM's assembler folds it.
    if let Some(rest) = tok.strip_prefix("getelementptr ") {
        let (inbounds, rest) = match rest.strip_prefix("inbounds ") {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let body = rest
            .trim()
            .strip_prefix('(')
            .and_then(|body| body.strip_suffix(')'))
            .ok_or_else(|| anyhow!("bad getelementptr constant `{tok}`"))?;
        let parts = split_top_level(body);
        if parts.len() < 2 {
            bail!("bad getelementptr constant `{tok}`");
        }
        let BasicTypeEnum::PointerType(_) = ty else {
            bail!("getelementptr constant used as non-pointer {ty:?}");
        };
        let pointee = basic_type(ctx, parts[0].trim())?;
        let (base_ty, base) = ty_and_val(&parts[1])?;
        let base_ty = basic_type(ctx, base_ty)?;
        if base_ty != ty {
            bail!(
                "getelementptr base type {} disagrees with operand type {} in `{tok}`",
                base_ty.print_to_string(),
                ty.print_to_string()
            );
        }
        let base = constant(ctx, module, base_ty, base)?.into_pointer_value();
        let mut indices = Vec::with_capacity(parts.len() - 2);
        for part in &parts[2..] {
            let (index_ty, index) = ty_and_val(part)?;
            let BasicTypeEnum::IntType(index_ty) = basic_type(ctx, index_ty)? else {
                bail!("getelementptr index is not an integer in `{tok}`");
            };
            indices.push(int_constant(index_ty, index)?.into_int_value());
        }
        // SAFETY: the indices are integer constants over a pointer constant;
        // LLVM's constant folder checks them against `pointee` like its
        // assembler does, and the verifier runs on the finished module.
        let address = unsafe {
            if inbounds {
                base.const_in_bounds_gep(pointee, &indices)
            } else {
                base.const_gep(pointee, &indices)
            }
        };
        return Ok(address.into());
    }
    Ok(match tok {
        // The null of the OPERAND's type, not of address space 0: RS4GC emits
        // `store ptr addrspace(1) null, ptr %slot`, and an addrspace(0) null
        // stored into an `alloca ptr addrspace(1)` is a verifier error, not a
        // silent coercion (#7982).
        "null" => match ty {
            BasicTypeEnum::PointerType(t) => t.const_null().into(),
            _ => ctx.ptr_type(AddressSpace::default()).const_null().into(),
        },
        "undef" => match ty {
            BasicTypeEnum::FloatType(t) => t.get_undef().into(),
            BasicTypeEnum::IntType(t) => t.get_undef().into(),
            BasicTypeEnum::PointerType(t) => t.get_undef().into(),
            BasicTypeEnum::VectorType(t) => t.get_undef().into(),
            other => bail!("undef of unsupported type {other:?}"),
        },
        // `insertelement <4 x i32> poison, ...` seeds `expr/channel.rs`'s
        // lane-0 splat, so a vector poison is an emitted form, not a corner.
        "poison" => match ty {
            BasicTypeEnum::FloatType(t) => t.get_poison().into(),
            BasicTypeEnum::IntType(t) => t.get_poison().into(),
            BasicTypeEnum::PointerType(t) => t.get_poison().into(),
            BasicTypeEnum::VectorType(t) => t.get_poison().into(),
            other => bail!("poison of unsupported type {other:?}"),
        },
        "true" => ctx.bool_type().const_int(1, false).into(),
        "false" => ctx.bool_type().const_int(0, false).into(),
        "zeroinitializer" => match ty {
            BasicTypeEnum::FloatType(t) => t.const_zero().into(),
            BasicTypeEnum::IntType(t) => t.const_zero().into(),
            BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
            BasicTypeEnum::PointerType(t) => t.const_null().into(),
            // The all-zero `shufflevector` mask (`channel.rs`'s splat).
            BasicTypeEnum::VectorType(t) => t.const_zero().into(),
            other => bail!("zeroinitializer of unsupported type {other:?}"),
        },
        _ => match ty {
            BasicTypeEnum::FloatType(t) => {
                // LLVM hex-float form is raw IEEE-754 bits — exactly how
                // NaN-boxed constants must survive.
                if let Some(hex) = tok.strip_prefix("0x") {
                    let bits = u64::from_str_radix(hex, 16)
                        .map_err(|_| anyhow!("bad hex float `{tok}`"))?;
                    t.const_float(f64::from_bits(bits)).into()
                } else {
                    t.const_float(
                        tok.parse::<f64>()
                            .map_err(|_| anyhow!("bad float `{tok}`"))?,
                    )
                    .into()
                }
            }
            BasicTypeEnum::IntType(t) => return int_constant(t, tok),
            BasicTypeEnum::VectorType(t) => return vector_constant(ctx, module, t, tok),
            other => bail!("cannot materialize `{tok}` as {other:?}"),
        },
    })
}

/// A decimal integer literal at its operand's width, with the text parser's
/// semantics: LLVM reads the literal at arbitrary precision, then sign-extends
/// (negative) or zero-extends (non-negative) and truncates it to the width.
///
/// `IntType::const_int` takes ONE 64-bit word, and this used to hand it
/// `v as u64` for every width — so an `i128` operand kept only its low word.
/// `NativeRep::SmallBigInt` lowers every BigInt literal that fits in `i128`
/// to exactly such an operand (`trunc i128 1180591620717411303424 to i64`,
/// `ashr i128 …, 64`), and this reader is the default only for split modules:
/// in a split module `2n ** 70n` stopped equalling the literal `2n ** 70n`,
/// which read back as `0n`, while every single-unit build was right (#10545).
/// Widths above 64 now build the full two's-complement words.
fn int_constant<'ctx>(t: IntType<'ctx>, tok: &str) -> Result<BasicValueEnum<'ctx>> {
    let bad = || anyhow!("bad integer `{tok}`");
    // (low word, high word, negative). A non-negative literal may use the
    // whole unsigned range of an `i128`, as LLVM's assembler accepts.
    let (low, high, negative) = if tok.starts_with('-') {
        let v: i128 = tok.parse().map_err(|_| bad())?;
        (v as u64, (v >> 64) as u64, true)
    } else {
        let v: u128 = tok.parse().map_err(|_| bad())?;
        (v as u64, (v >> 64) as u64, false)
    };
    let width = t.get_bit_width();
    if width <= 64 {
        return Ok(t.const_int(low, negative).into());
    }
    // `basic_type` names no integer wider than `i128`; a wider one would need
    // sign extension past the two words parsed above, so refuse it loudly.
    if width > 128 {
        bail!("integer literal `{tok}` for i{width}: the reader builds at most i128");
    }
    Ok(t.const_int_arbitrary_precision(&[low, high]).into())
}

/// `<i64 207232172546, i64 0>` — an LLVM constant vector literal.
///
/// Perry emits one as the seed operand of the #8122/#8204 header-image
/// `insertelement` (`function.rs`, `codegen/string_pool.rs`) and another as
/// `channel.rs`'s all-zero `<4 x i32>` accumulator seed. Every element of a
/// vector literal is itself a constant, so this recurses through `constant`
/// with the vector's element type and cross-checks the per-element type token
/// — a `<2 x i64>` whose elements claim `i32` is a codegen bug worth a loud
/// error, not a silent truncation.
fn vector_constant<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    ty: VectorType<'ctx>,
    tok: &str,
) -> Result<BasicValueEnum<'ctx>> {
    let body = tok
        .strip_prefix('<')
        .and_then(|t| t.strip_suffix('>'))
        .ok_or_else(|| anyhow!("cannot materialize `{tok}` as a vector constant"))?;
    let elem_ty = ty.get_element_type();
    let mut elems: Vec<BasicValueEnum<'ctx>> = Vec::new();
    for part in split_top_level(body) {
        let (part_ty_tok, val_tok) = ty_and_val(&part)?;
        let part_ty = basic_type(ctx, part_ty_tok)?;
        if part_ty != elem_ty {
            bail!("vector constant `{tok}` element type `{part_ty_tok}` is not the element type");
        }
        elems.push(constant(ctx, module, part_ty, val_tok)?);
    }
    if elems.len() as u32 != ty.get_size() {
        bail!(
            "vector constant `{tok}` has {} elements, type has {}",
            elems.len(),
            ty.get_size()
        );
    }
    Ok(VectorType::const_vector(&elems).into())
}
