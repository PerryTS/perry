//! COST A: past the work bound the solve widens (`Model::past_work_bound`,
//! `Model::add_tokens`) and finishes: facts no later arrival touched stay,
//! the rest are unknown. Before, the program got no facts at all.
use super::*;

/// A cheap precise part (`a.v`) and an expensive product after it: N
/// receivers times N methods (CXCTX: 2N^2+N instances).
fn program(n: usize) -> String {
    let mut s = String::from(
        "class A { constructor(public v: number) {} }\n\
         const a = new A(1);\n\
         export const cheap = a.v;\n\
         class Box { constructor(public x: number) {} }\n",
    );
    for i in 0..n {
        s += &format!("function f{i}(this: Box) {{ return {{ y: this.x }}; }}\n");
    }
    let fs: Vec<String> = (0..n).map(|i| format!("f{i}")).collect();
    let bs: Vec<String> = (0..n).map(|i| format!("new Box({i})")).collect();
    s += &format!(
        "const fs = [{}];\nconst bs = [{}];\n\
         for (const b of bs) {{ for (const f of fs) {{ const o: any = b; o.f = f; export_y(o.f().y); }} }}\n\
         function export_y(y: number) {{ return y; }}\n",
        fs.join(", "),
        bs.join(", ")
    );
    s
}

fn run(src: &str, bound: u64) -> ProgramFacts {
    let mut cfg = FactsConfig::default();
    cfg.max_work = Some(bound);
    facts_with(src, cfg)
}

fn verdicts(pf: &ProgramFacts) -> Vec<(u32, String, String)> {
    pf.sites
        .iter()
        .map(|s| (s.byte_offset, s.key.clone(), format!("{:?}", s.verdict)))
        .collect()
}

fn proven(v: &str) -> bool {
    !v.starts_with("No")
}

/// The cheap site stays proven past the bound; the product is not claimed.
#[test]
fn past_the_bound_the_settled_part_keeps_its_facts() {
    let src = program(8);
    let full = run(&src, 50_000_000);
    assert!(!full.stats.widened && !full.stats.aborted);
    let at = src.find("a.v").unwrap() as u32;
    let cheap = |pf: &ProgramFacts| {
        verdicts(pf)
            .into_iter()
            .filter(|(o, k, _)| *o >= at && k == "v")
            .min_by_key(|(o, _, _)| *o)
            .unwrap_or_else(|| panic!("site a.v in\n{}", pf.dump_text()))
            .2
    };
    assert!(proven(&cheap(&full)), "{}", cheap(&full));
    for d in [2u64, 4, 8, 16] {
        let c = run(&src, full.stats.work / d);
        eprintln!(
            "bound {} work {} instances {} (full {}) widened {} aborted {} cheap {}",
            full.stats.work / d,
            c.stats.work,
            c.stats.instances,
            full.stats.instances,
            c.stats.widened,
            c.stats.aborted,
            proven(&cheap(&c))
        );
    }
    let bound = full.stats.work / 4;
    let cut = run(&src, bound);
    assert!(
        cut.stats.widened && !cut.stats.aborted,
        "work {}",
        cut.stats.work
    );
    assert_eq!(cheap(&cut), cheap(&full));
    // Past the bound no new calling context: fewer runs than the product.
    assert!(
        cut.stats.instances < full.stats.instances,
        "{} runs",
        cut.stats.instances
    );
}

/// At every bound a widened solve claims nothing the full solve does not:
/// each proven verdict equals the unbounded one. A late arrival into the
/// precise receiver (`a2` gets a `B` after the product) is the control.
#[test]
fn widened_verdicts_are_a_subset_of_the_full_solve() {
    for src in [
        program(4),
        program(4)
            + "class B { constructor(public v: number, public w: number) {} }\n\
                      let a2: any = new A(2);\nexport const late = a2.v;\n\
                      for (const b of bs) { a2 = new B(3, 4); }\n",
    ] {
        let full = run(&src, 50_000_000);
        assert!(!full.stats.widened);
        let fv = verdicts(&full);
        let mut widened = 0;
        let mut b = 1u64;
        while b < full.stats.work {
            let cut = run(&src, b);
            if cut.stats.aborted {
                assert!(cut
                    .sites
                    .iter()
                    .all(|s| matches!(s.verdict, Verdict::No(_))));
            } else {
                widened += cut.stats.widened as u32;
                let cv = verdicts(&cut);
                for (o, k, v) in &cv {
                    if proven(v) {
                        let f = fv.iter().find(|(fo, fk, _)| fo == o && fk == k);
                        assert_eq!(
                            f.map(|f| &f.2),
                            Some(v),
                            "bound {b}: site {k}@{o} claims {v}"
                        );
                    }
                }
            }
            b = b * 5 / 4 + 1;
        }
        assert!(widened > 0);
    }
}

/// A low work bound restarts from the same program in the fallback
/// domain. A second receiver invalidates the first program's mono proof.
#[test]
fn fallback_proves_independent_method_and_observes_second_receiver() {
    for (mutation, expected) in [("", 1), ("if (Date.now()) x = new B();", 2)] {
        let src = format!(
            "class A {{ m() {{ return 1; }} }} class B {{ m() {{ return 2; }} }}
             let x: any = new A(); {mutation} console.log(x.m());"
        );
        let full = run(&src, 0);
        let cut = run(&src, 1);
        assert!(cut.stats.widened && !cut.stats.aborted && !cut.stats.widened_stop);
        let method = |pf: &ProgramFacts| pf.sites.iter()
            .find(|s| s.key == "m" && s.is_call).expect("method site").clone();
        let f = method(&full);
        let c = method(&cut);
        assert_eq!(f.targets.len(), expected, "full {mutation}");
        assert_eq!(c.targets, f.targets);
        assert_eq!(c.target_fns, f.target_fns);
        assert_eq!(c.verdict, f.verdict);
        assert_eq!(c.holder_class, f.holder_class);
        assert_eq!(c.closed_methods, f.closed_methods);
        assert_eq!(matches!(c.verdict, Verdict::T0Mono), expected == 1);
    }
}

fn bound_marker(source: &str, expected: Verdict) {
    let facts = run(source, 0);
    assert!(!facts.stats.aborted);
    let marker = facts.sites.iter().find(|s| s.key == "marker" && s.is_call)
        .expect("reachable marker must have a site record");
    assert_eq!(marker.verdict, expected, "targets {:?}", marker.targets);
    if expected == Verdict::T0Mono {
        assert_eq!(marker.target_fns.len(), 1);
        assert!(marker.targets[0].contains("Only::marker"), "targets {:?}", marker.targets);
    }
}

#[test]
fn captured_spread_dispatch() { bound_marker(include_str!("dispatch.js"), Verdict::T0Mono); }
#[test]
fn captured_explicit_dispatch() { bound_marker(include_str!("dispatch-fixed.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_receiver() { bound_marker(include_str!("spread.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_mixed() { bound_marker(include_str!("mixed.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_absent_receiver() { bound_marker(include_str!("empty.js"), Verdict::Throws); }


#[test]
fn explicit_mixed_order_control() {
    bound_marker(include_str!("mixed.js").replace("...[new Earlier()]", "new Earlier()").as_str(), Verdict::T0Mono);
}

#[test]
fn ordinary_spread_mixed_order_control() {
    let source = include_str!("mixed.js").replace("const make = choose.bind(null, new Earlier(), ...[new Earlier()], new Only());", "")
        .replace("make(new Later())", "choose(new Earlier(), ...[new Earlier()], new Only(), new Later())");
    bound_marker(&source, Verdict::T0Mono);
}

#[test]
fn selected_bound_spread() { bound_marker(include_str!("select-bound.js"), Verdict::T0Mono); }
#[test]
fn selected_bound_spread_fixed_selector() { bound_marker(include_str!("select-fixed.js"), Verdict::T0Mono); }
#[test]
fn selected_bound_explicit_capture() { bound_marker(include_str!("select-explicit-bind.js"), Verdict::T0Mono); }
#[test]
fn aliased_bound_spread() { bound_marker(include_str!("aliased.js"), Verdict::T0Mono); }

#[test]
fn captured_spread_operand_order() { bound_marker(include_str!("source-operand.js"), Verdict::T0Mono); }
#[test]
fn captured_explicit_operand_order() { bound_marker(include_str!("source-operand-explicit.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_operand_fixed() { bound_marker(include_str!("source-operand-fixed.js"), Verdict::T0Mono); }

#[test]
fn ordinary_mixed_arguments_activate_the_selected_method() {
    bound_marker(include_str!("ordinary-dispatch.js"), Verdict::T0Mono);
}

#[test]
fn ordered_argument_activates_selected_callback() {
    bound_marker(include_str!("ordered-activation.js"), Verdict::T0Mono);
}

#[test]
fn ordered_moved_argument_keeps_callback_dormant() {
    let facts = run(include_str!("ordered-activation-moved.js"), 0);
    assert!(!facts.stats.aborted);
    assert!(!facts.sites.iter().any(|s| s.key == "marker" && s.is_call));
}
fn check_marker_pair(src: &str, expected: Option<(u32, &str)>) {
    for bound in [0, 1] {
        let facts = run(src, bound);
        assert!(!facts.stats.aborted);
        assert_eq!(facts.stats.widened, bound == 1);
        let marker = facts.sites.iter().find(|s| s.key == "marker" && s.is_call);
        match expected {
            Some((offset, target)) => {
                let site = marker.expect("reachable marker");
                assert_eq!(site.byte_offset, offset);
                assert_eq!(site.verdict, Verdict::T0Mono);
                assert_eq!(site.targets.as_slice(), [target]);
                assert_eq!(site.target_fns.len(), 1);
            }
            // The precise solve proves the body dead: no site. The fallback
            // joins the boxes and may run the body; a site it publishes there
            // is never executed, and must still name the one method it can call.
            None if bound == 0 => assert!(marker.is_none(), "bound {bound}: {:?}", marker.map(|s| (&s.targets, s.byte_offset))),
            None => if let Some(site) = marker {
                assert_eq!(site.verdict, Verdict::T0Mono);
                assert_eq!(site.targets.len(), 1);
                assert_eq!(site.target_fns.len(), 1);
            },
        }
    }
}

#[test]
fn compare_dormant() { check_marker_pair(include_str!("dormant.js"), None); }
#[test]
fn compare_positive() { check_marker_pair(include_str!("positive.js"), Some((101, "t.ts:OnlyInDormant::marker#3"))); }
#[test]
fn compare_dispatch() { check_marker_pair(include_str!("dispatch.js"), Some((112, "t.ts:Only::marker#2"))); }
#[test]
fn compare_ordered_activation() { check_marker_pair(include_str!("ordered-activation.js"), Some((114, "t.ts:Only::marker#4"))); }
#[test]
fn compare_ordered_activation_fixed() { check_marker_pair(include_str!("ordered-activation-fixed.js"), Some((114, "t.ts:Only::marker#4"))); }
#[test]
fn compare_ordered_activation_moved() { check_marker_pair(include_str!("ordered-activation-moved.js"), None); }

/// WIDEN22's recurrent arity: each round binds one more captured argument
/// (`y = y(F, F)` with `y` bound to `bind`). The fallback keys made calls and
/// bound values by a capped argument count, so the solve reaches its fixpoint.
#[test]
fn fallback_rebind_arity_is_finite() {
    let facts = run(include_str!("rebind-arity.js"), 1);
    assert!(!facts.stats.aborted);
    assert!(facts.stats.widened);
}

/// A precise solve past its node / points-to bound continues in the finite
/// fallback (no program without facts): the reachable marker is still proven.
#[test]
fn size_bound_selects_the_fallback() {
    let mut cfg = FactsConfig::default();
    cfg.max_pts = Some(8);
    let facts = facts_with(include_str!("positive.js"), cfg);
    assert!(!facts.stats.aborted);
    assert!(facts.stats.widened);
    let site = facts.sites.iter().find(|s| s.key == "marker" && s.is_call).expect("marker");
    assert_eq!(site.verdict, Verdict::T0Mono);
}

fn bound_marker(source: &str, expected: Verdict) {
    let facts = run(source, 0);
    assert!(!facts.stats.aborted);
    let marker = facts.sites.iter().find(|s| s.key == "marker" && s.is_call)
        .expect("reachable marker must have a site record");
    assert_eq!(marker.verdict, expected, "targets {:?}", marker.targets);
    if expected == Verdict::T0Mono {
        assert_eq!(marker.target_fns.len(), 1);
        assert!(marker.targets[0].contains("Only::marker"), "targets {:?}", marker.targets);
    }
}

#[test]
fn captured_spread_dispatch() { bound_marker(include_str!("dispatch.js"), Verdict::T0Mono); }
#[test]
fn captured_explicit_dispatch() { bound_marker(include_str!("dispatch-fixed.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_receiver() { bound_marker(include_str!("spread.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_mixed() { bound_marker(include_str!("mixed.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_absent_receiver() { bound_marker(include_str!("empty.js"), Verdict::Throws); }


#[test]
fn explicit_mixed_order_control() {
    bound_marker(include_str!("mixed.js").replace("...[new Earlier()]", "new Earlier()").as_str(), Verdict::T0Mono);
}

#[test]
fn ordinary_spread_mixed_order_control() {
    let source = include_str!("mixed.js").replace("const make = choose.bind(null, new Earlier(), ...[new Earlier()], new Only());", "")
        .replace("make(new Later())", "choose(new Earlier(), ...[new Earlier()], new Only(), new Later())");
    bound_marker(&source, Verdict::T0Mono);
}

#[test]
fn selected_bound_spread() { bound_marker(include_str!("select-bound.js"), Verdict::T0Mono); }
#[test]
fn selected_bound_spread_fixed_selector() { bound_marker(include_str!("select-fixed.js"), Verdict::T0Mono); }
#[test]
fn selected_bound_explicit_capture() { bound_marker(include_str!("select-explicit-bind.js"), Verdict::T0Mono); }
#[test]
fn aliased_bound_spread() { bound_marker(include_str!("aliased.js"), Verdict::T0Mono); }

#[test]
fn captured_spread_operand_order() { bound_marker(include_str!("source-operand.js"), Verdict::T0Mono); }
#[test]
fn captured_explicit_operand_order() { bound_marker(include_str!("source-operand-explicit.js"), Verdict::T0Mono); }
#[test]
fn captured_spread_operand_fixed() { bound_marker(include_str!("source-operand-fixed.js"), Verdict::T0Mono); }

#[test]
fn ordinary_mixed_arguments_activate_the_selected_method() {
    bound_marker(include_str!("ordinary-dispatch.js"), Verdict::T0Mono);
}

#[test]
fn ordered_argument_activates_selected_callback() {
    bound_marker(include_str!("ordered-activation.js"), Verdict::T0Mono);
}

#[test]
fn ordered_moved_argument_keeps_callback_dormant() {
    let facts = run(include_str!("ordered-activation-moved.js"), 0);
    assert!(!facts.stats.aborted);
    assert!(!facts.sites.iter().any(|s| s.key == "marker" && s.is_call));
}
