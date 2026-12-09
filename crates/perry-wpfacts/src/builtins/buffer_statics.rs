//! BUFCALL: the statics of the realm's `Buffer` constructor (perry-runtime
//! native_module/callable_exports/buffer_constructor.rs, Node lib/buffer.js)
//! called as function values: `const B = Buffer; B.alloc(n)`, a member call
//! whose callee is read (`Buffer.allocUnsafe(n)` where `Buffer` is a global
//! reference, as under a native host, or `require("buffer").Buffer`), and
//! the receiver-less `NativeMethodCall { module: "buffer" }` folds of
//! `allocUnsafeSlow` / `copyBytesFrom`. The by-name folds the HIR lowers to
//! `Expr::Buffer*` keep their generator arms; a call of the value does what
//! those arms model: the result is a Buffer view whose elements are Numbers,
//! its [[ViewedArrayBuffer]] a fresh ArrayBuffer or the Buffer pool, and the
//! operands are read as the fold reads them. None of these statics reads its
//! this value (lib/buffer.js defines them as plain functions on `Buffer`;
//! the runtime dispatch `("buffer.Buffer", k)` takes no receiver): the
//! receiver of the call is handed to no one.
use super::*;

/// One static of `Buffer` the solver models, by its realm identity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BufferStatic {
    Alloc,
    AllocUnsafe,
    AllocUnsafeSlow,
    From,
    Of,
    CopyBytesFrom,
    Concat,
    ByteLength,
    IsBuffer,
    IsEncoding,
    Compare,
}

impl BufferStatic {
    /// The static whose realm identity is `identity` (`Buffer.alloc`: the
    /// `native Buffer alloc Buffer.alloc` declaration). Any other identity
    /// (`Buffer.fromBase64` is `Uint8Array.fromBase64`) is not one.
    pub(crate) fn of_identity(identity: &str) -> Option<Self> {
        Some(match identity.strip_prefix("Buffer.")? {
            "alloc" => Self::Alloc,
            "allocUnsafe" => Self::AllocUnsafe,
            "allocUnsafeSlow" => Self::AllocUnsafeSlow,
            "from" => Self::From,
            "of" => Self::Of,
            "copyBytesFrom" => Self::CopyBytesFrom,
            "concat" => Self::Concat,
            "byteLength" => Self::ByteLength,
            "isBuffer" => Self::IsBuffer,
            "isEncoding" => Self::IsEncoding,
            "compare" => Self::Compare,
            _ => return None,
        })
    }

    /// The realm identity of the static (its token's `Native::Member`).
    pub(crate) fn identity(self) -> &'static str {
        match self {
            Self::Alloc => "Buffer.alloc",
            Self::AllocUnsafe => "Buffer.allocUnsafe",
            Self::AllocUnsafeSlow => "Buffer.allocUnsafeSlow",
            Self::From => "Buffer.from",
            Self::Of => "Buffer.of",
            Self::CopyBytesFrom => "Buffer.copyBytesFrom",
            Self::Concat => "Buffer.concat",
            Self::ByteLength => "Buffer.byteLength",
            Self::IsBuffer => "Buffer.isBuffer",
            Self::IsEncoding => "Buffer.isEncoding",
            Self::Compare => "Buffer.compare",
        }
    }
}

/// The static `owner.key` a receiver-less `NativeMethodCall` is the HIR's
/// fold of (`perry_hir::folded_call::native_static_fold`:
/// `Buffer.allocUnsafeSlow`, `Buffer.copyBytesFrom`) when it is a `Buffer`
/// static: its identity.
pub(crate) fn folded_static(owner: &str, key: &str) -> Option<&'static str> {
    if owner != "Buffer" {
        return None;
    }
    BufferStatic::of_identity(&format!("Buffer.{key}")).map(BufferStatic::identity)
}

/// `call` of static `s` (run inside `with_native`).
pub(crate) fn buffer_static_call(m: &mut Model, s: BufferStatic, call: CallId) {
    let args = m.calls[call as usize].args.clone();
    match s {
        // lib/buffer.js `alloc` / `allocUnsafeSlow`: `new FastBuffer(size)`
        // over its own ArrayBuffer (perry-runtime buffer/from.rs: unpooled
        // provenance), as the generator's `BufferAlloc` arm births it.
        BufferStatic::Alloc | BufferStatic::AllocUnsafeSlow => {
            let view = site_tmpl(m, call, "Buffer");
            sources(m, view, &args, false);
            elements(m, call, view);
        }
        // `allocUnsafe`, `of` and `copyBytesFrom` may view the pool
        // (lib/buffer.js `allocate`, `allocPool`), as the generator's
        // `BufferAllocUnsafe` arm and the `BufferFrom` of an array have it.
        BufferStatic::AllocUnsafe | BufferStatic::Of | BufferStatic::CopyBytesFrom => {
            let view = pooled(m, call);
            sources(m, view, &args, false);
            elements(m, call, view);
        }
        // `Buffer.from(data, ..)`: an ArrayBuffer is viewed, anything else
        // is copied into a fresh or pooled buffer (`Cons::ViewedBuffer`), as
        // the generator's `BufferFrom` arm has it.
        BufferStatic::From => {
            let view = site_view(m, call, "Buffer");
            sources(m, view, &args, true);
            elements(m, call, view);
        }
        // `Buffer.concat(list, totalLength)`: the list's elements are read
        // (the generator's `BufferConcat` arm iterates its operands), the
        // bytes copied into a pooled buffer.
        BufferStatic::Concat => {
            for &a in &args {
                let _ = iterate(m, call, a);
            }
            let view = pooled(m, call);
            elements(m, call, view);
        }
        // The generator's arms for these (`BufferByteLength`,
        // `BufferIsBuffer`, ...) read their operands as primitive builtin
        // operands; the result is the primitive the static returns.
        BufferStatic::ByteLength
        | BufferStatic::IsBuffer
        | BufferStatic::IsEncoding
        | BufferStatic::Compare => {
            for &a in &args {
                implicit(m, a, "primitive builtin operand");
            }
            let p = match s {
                BufferStatic::ByteLength | BufferStatic::Compare => prim::NUM,
                _ => prim::BOOL,
            };
            ret_prim(m, call, p);
        }
    }
}

/// A Buffer view born at `call` whose [[ViewedArrayBuffer]] is the pool.
fn pooled(m: &mut Model, call: CallId) -> Tok {
    let view = site_view(m, call, "Buffer");
    let pool = buffer_pool(m);
    let f = viewed_buffer(m, view);
    m.add_tok(f, pool);
    view
}

/// The operands of a Buffer birth, as the generator's `BufferFrom` /
/// `BufferAlloc` arm reads them: each is a typed-array source (its
/// conversion protocol may run) whose buffer the view may share; with
/// `viewed`, the first one is the source whose ArrayBuffer the view views,
/// or else the view has a fresh (pooled) buffer.
fn sources(m: &mut Model, view: Tok, args: &[NodeId], viewed: bool) {
    let pool = buffer_pool(m);
    for (i, &a) in args.iter().enumerate() {
        if viewed && i == 0 {
            m.cons(
                a,
                Cons::ViewedBuffer {
                    view,
                    fresh: Some(pool),
                    share: false,
                },
            );
        }
        implicit(m, a, "typed-array source");
        m.cons(a, Cons::ShareBuffer { ta: view });
    }
}

fn implicit(m: &mut Model, a: NodeId, why: &str) {
    let reason = m.reason(why);
    let region = m.thrown;
    m.cons(
        a,
        Cons::Implicit {
            reason,
            proto: Protocol::Any,
            region,
        },
    );
}

/// The view is the result; its elements are Numbers.
fn elements(m: &mut Model, call: CallId, view: Tok) {
    let fa = m.field_any(view);
    m.add_prim(fa, prim::NUM);
    ret_tok(m, call, view);
}
