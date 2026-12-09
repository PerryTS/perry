//! URL-FRESH: `url.pathToFileURL(path, options)` is declared by the runtime
//! (url_hooks.rs `url_path_to_file_url`, the function both dispatch arms call:
//! reads `options.windows`, returns a fresh URL object, url/node_compat.rs
//! `href::new_url_object`); that object is the URL `new URL(href)` makes, the
//! `URL` birth of constructors.rs, with its modelled members. No unknown value
//! (pino thread-stream `pathToFileURL(filename).href`).
//! `PERRY_FACTS_URLFRESH=0`: off (an object of the realm prototype
//! `URL.prototype`, not the URL birth).
use super::*;
use crate::model::TmplKind;

const SRC: &str = r#"function req(s: string): any { if (s === "url") { return require("url"); } return {}; }
const { pathToFileURL } = req("url");
const u: any = pathToFileURL(String(process.argv[2]), { windows: false });
class R { v: any; h: any; constructor(v: any, h: any) { this.v = v; this.h = h; } }
const r = new R(u, u.href);
console.log(r.v, r.h);
"#;

#[test]
fn path_to_file_url_returns_the_url_birth() {
    let pf = facts(SRC);
    let v = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(
        !v.top && v.funcs == 0 && v.objs.is_empty() && v.builtin_objs == 1,
        "{v:?}"
    );
    let h = field(tmpl(&pf, "R"), "h").kind.clone();
    assert!(!h.top && h.prims & crate::model::prim::STR != 0, "{h:?}");
    let reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.module == 0 && !s.is_call && s.key == "href")
        .collect();
    assert!(!reads.is_empty());
    for s in reads {
        assert!(!s.receiver_values.is_empty(), "{s:?}");
        for r in &s.receiver_values {
            assert!(
                matches!(r.template_kind, Some(TmplKind::BObj { what: "URL", .. })),
                "{r:?}"
            );
        }
    }
}

#[test]
fn its_href_is_a_url_getter_read() {
    let pf = facts(SRC);
    let reads = crate::url_getter_reads_of(&pf, 0);
    assert!(reads.iter().any(|(_, k)| k == "href"), "{reads:?}");
}
