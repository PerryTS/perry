use perry_wpfacts::{compute, FactsConfig};
fn main() {
    let path = std::env::args().nth(1).expect("fixture");
    let source = std::fs::read_to_string(path).unwrap();
    let module = perry_parser::parse_typescript(&source, "t.ts").expect("parse");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lower");
    perry_hir::monomorphize_module(&mut hir);
    let facts = compute(&[("t.ts".into(), &hir)], &FactsConfig {
        diagnostics: true, max_work: Some(50_000_000), ..Default::default()
    });
    println!("body_reach.complete={}", facts.body_reach.complete);
    assert!(facts.body_reach.complete);
    println!("aborted={} widened={}", facts.stats.aborted, facts.stats.widened);
    assert!(!facts.stats.aborted && !facts.stats.widened);
    for template in &facts.templates {
        if template.display.contains("Target") {
            for field in &template.fields {
                if ["cb", "obj", "nxUnused", "nxChosen", "nxPayload", "fresh"].contains(&field.key.as_str()) {
                    println!("field {}.{} definite={} post={} top={}", template.display, field.key,
                        field.definite, field.writers_post, field.kind.top);
                }
            }
        }
    }
    for function in &hir.functions {
        if ["picked", "sink", "getterHit"].contains(&function.name.as_str()) {
            println!("body {} active={}", function.name,
                facts.body_reach.bodies.iter().any(|(_, id, _)| *id == function.id));
        }
    }
    for site in &facts.sites {
        if site.key.ends_with("itness") {
            let mut names: Vec<_> = site.receiver_values.iter().map(|r| r.display.clone()).collect();
            names.extend(site.receivers.iter().cloned());
            names.sort(); names.dedup();
            println!("site {} top={} receivers={:?}", site.key, site.top, names);
        }
    }
}
