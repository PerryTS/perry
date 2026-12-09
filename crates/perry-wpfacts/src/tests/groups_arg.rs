//! PCFB5 rule GROUPS-ARG (ECMA-262 22.2.6.11 RegExp.prototype[@@replace]
//! step 14.k: namedCaptures is appended to the replacer arguments only when
//! it is not undefined; 22.2.7.2 RegExpBuiltinExec step 33: `groups` is
//! undefined when the pattern declares no group name; 22.1.3.19 step 6.b:
//! a String search passes (searchString, position, string)).
//! Before, every `replace` callback was given a groups object born per
//! birth context (workbench.js `_format`: `/\{(\d+)\}/g` with a callback,
//! 12768 groups tokens in one callback local), and every `exec` record had
//! one.
//! Node v26.12.1: `"a{1}b".replace(/\{(\d+)\}/g, function () { return
//! arguments.length; })` is "a4b"; with `(?<n>\d+)` the fifth argument is an
//! object; `"ab".replace("a", function () { return arguments.length; })`
//! is "3b".

use super::*;

fn src(pattern: &str) -> String {
    format!(
        "class Box {{ v: any; constructor(v: any) {{ this.v = v; }} }}
class Rec {{ v: any; constructor(v: any) {{ this.v = v; }} }}
let seen: any = null;
const s = \"a{{1}}b\".replace({pattern}, (m: string, p: string, o: any, t: any, g: any) => {{ seen = new Box(g); return p; }});
console.log(s, seen);
const r: any = {pattern}.exec(\"a{{1}}b\");
console.log(new Rec(r ? r.groups : null).v);
"
    )
}

const PLAIN: &str = "/\\{(\\d+)\\}/g";
const LOOKBEHIND: &str = "/(?<=a)\\{(\\d+)\\}/g";
const NAMED: &str = "/\\{(?<n>\\d+)\\}/g";

fn groups_in(pf: &ProgramFacts, c: &str) -> bool {
    // The groups object is the one builtin object either value may hold.
    field(tmpl(pf, c), "v").kind.builtin_objs > 0
}

#[test]
fn no_group_name_no_groups_object() {
    for p in [PLAIN, LOOKBEHIND] {
        let pf = facts(&src(p));
        assert!(
            !groups_in(&pf, "Box"),
            "{p}: the callback gets no groups object\n{}",
            pf.dump_text()
        );
        assert!(!groups_in(&pf, "Rec"), "{p}: exec's groups is undefined");
    }
}

#[test]
fn a_group_name_passes_the_groups_object() {
    let pf = facts(&src(NAMED));
    assert!(
        groups_in(&pf, "Box"),
        "named: the callback gets the groups object"
    );
    assert!(groups_in(&pf, "Rec"), "named: exec's groups is an object");
}

#[test]
fn string_search_passes_no_groups() {
    let pf = facts(&src("\"{1}\""));
    assert!(
        !groups_in(&pf, "Box"),
        "a String search passes no groups object"
    );
}

/// Negative control: with rule GROUPS-ARG off the callback gets a groups
/// object without a group name.
#[test]
fn sabotage_groupsarg_passes_a_groups_object() {
    let pf = facts_with(
        &src(PLAIN),
        FactsConfig {
            sabotage: Some("groupsarg".into()),
            ..Default::default()
        },
    );
    assert!(
        groups_in(&pf, "Box"),
        "sabotage: the callback gets a groups object"
    );
}
