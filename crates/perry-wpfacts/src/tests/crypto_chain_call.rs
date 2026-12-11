//! Rule CHAIN-IS-CALL (SKS3): `perry_transform::crypto_hash_chain` rewrites
//! a hash chain the program cannot name (`createHmac(a, key).update(x)
//! .digest(e)` with a non-literal key, a block-local `const h =
//! createHash(a)`) onto `crypto.__perryHashChainInit` / `__perryHmacChainInit`
//! / `__perryHashChainUpdate` / `__perryHashChainDigest` before the facts
//! run. The realm declares none of those names on the namespace: read as
//! members they were undefined and the call returned nothing, so a
//! `string | null` holding a digest held only `null` and codegen decided its
//! truthiness false (the Skelpo shop's presigned S3 download answered 200
//! with the file instead of a 302). Each such call is the node call it
//! replaced.

use super::*;
use crate::model::prim;

/// The program as perry compiles it: lowered, then the post-inline
/// cleanups (which hold the chain rewrite) run before the facts.
fn program(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    perry_transform::post_inline_cleanups(&mut hir);
    assert!(
        format!("{hir:?}").contains(perry_hir::crypto_chain::CHAIN_DIGEST),
        "the chain is rewritten to the handle-free calls"
    );
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.sabotage = sabotage.map(str::to_string);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

const R: &str = "import { createHash, createHmac } from \"node:crypto\";\n\
                 class R { v: any; constructor(v: any) { this.v = v; } }\n\
                 const on = process.argv.length > 0;\n";

/// The value `R.v` holds may be more than `null`.
fn holds_more_than_null(pf: &ProgramFacts) -> bool {
    let v = &field(tmpl(pf, "R"), "v").kind;
    v.top || v.prims & !prim::NULL != 0 || !v.objs.is_empty() || v.builtin_objs > 0
}

/// The shop's shape: a function returning `null` or a URL that embeds an
/// HMAC digest under a Buffer key.
const PRESIGN: &str = "function sig(k: Buffer): string {\n\
       return createHmac(\"sha256\", k).update(\"d\").digest(\"hex\");\n}\n\
     function url(): string | null {\n\
       if (!on) return null;\n\
       return `https://b/k?s=${sig(Buffer.from(\"k\"))}`;\n}\n\
     const r = new R(url());\nconsole.log(r.v);\n";

#[test]
fn hmac_chain_digest_is_a_value() {
    let pf = program(&format!("{R}{PRESIGN}"), None);
    assert!(
        holds_more_than_null(&pf),
        "{}",
        field(tmpl(&pf, "R"), "v").kind.desc()
    );
}

/// A block-local hash (`const h = createHash(a); h.update(x); h.digest(e)`)
/// is rewritten too.
#[test]
fn block_local_hash_digest_is_a_value() {
    let src = format!(
        "{R}function hashed(d: string): string | null {{\n\
           if (!on) return null;\n\
           const h = createHash(\"sha256\");\n\
           h.update(d);\n\
           return h.digest(\"base64\");\n}}\n\
         const r = new R(hashed(String(on)));\nconsole.log(r.v);\n"
    );
    let pf = program(&src, None);
    assert!(
        holds_more_than_null(&pf),
        "{}",
        field(tmpl(&pf, "R"), "v").kind.desc()
    );
}

/// Negative control: with the rule off the digest call returns nothing and
/// the field holds only `null`, the miscompile.
#[test]
fn sabotage_chaincall_leaves_only_null() {
    let pf = program(&format!("{R}{PRESIGN}"), Some("chaincall"));
    assert!(
        !holds_more_than_null(&pf),
        "{}",
        field(tmpl(&pf, "R"), "v").kind.desc()
    );
}
