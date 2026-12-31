//! Rule R-SPECIES-REALM: a built-in that makes its array with a constructor
//! (ArraySpeciesCreate, ECMA-262 10.4.2.3 step 8; `Array.from`, 23.1.2.1
//! steps 5.a and 11.a; `Array.of`, 23.1.2.3 step 4.a) returns what
//! `Construct(C, « length »)` returns. `%Array%` makes the built-in's own
//! array; every other constructor of the realm (a typed-array constructor,
//! `Object`, `Date`, a bound one, an unknown value) makes its own object,
//! and the call's result holds it.
//! `PERRY_FACTS_SABOTAGE=speciesrealm` constructs program constructors
//! alone: the result is claimed to be an Array.
use super::*;
use perry_hir::ValueKinds as K;

/// The kinds claimed for the calls named `key` in `src`.
fn kinds_under(src: &str, key: &str, sabotage: Option<&str>) -> u16 {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted);
    let at: Vec<u16> = pf
        .bindings
        .iter()
        .flat_map(|b| &b.value_kinds)
        .filter(|(_, k, _)| k == key)
        .map(|(_, _, kinds)| *kinds)
        .collect();
    at.iter().copied().reduce(|a, b| a | b).unwrap_or(K::ALL)
}

fn kinds(src: &str, key: &str) -> u16 {
    kinds_under(src, key, None)
}

/// `a.<call>` of an array whose `constructor` holds the species `species`.
fn with_species(species: &str, call: &str) -> String {
    format!(
        "const a: any = [0, 1, 2, 3];\n\
         a.constructor = {{ [Symbol.species]: {species} }};\n\
         const r: any = a.{call};\n\
         console.log(r);\n"
    )
}

#[test]
fn control_the_arrays_own_constructor_makes_an_array() {
    let plain = "const a: any = [0, 1, 2, 3];\nconst r: any = a.slice(1, 3);\nconsole.log(r);\n";
    assert_eq!(kinds(plain, "slice()"), K::ARRAY);
    assert_eq!(
        kinds(&with_species("Array", "slice(1, 3)"), "slice()"),
        K::ARRAY
    );
    assert_eq!(
        kinds(&with_species("Array.bind(null)", "slice(1, 3)"), "slice()"),
        K::ARRAY
    );
}

#[test]
fn control_a_nullish_species_makes_an_array() {
    assert_eq!(
        kinds(&with_species("null", "slice(1, 3)"), "slice()"),
        K::ARRAY
    );
    assert_eq!(
        kinds(&with_species("undefined", "slice(1, 3)"), "slice()"),
        K::ARRAY
    );
}

#[test]
fn species_object_makes_a_wrapper() {
    for (call, key) in [
        ("slice(1, 3)", "slice()"),
        ("splice(0, 1)", "splice()"),
        ("concat([4])", "concat()"),
        ("map((x: number) => x)", "map()"),
        ("filter((x: number) => x > 0)", "filter()"),
        ("flat()", "flat()"),
        ("flatMap((x: number) => [x])", "flatMap()"),
    ] {
        let k = kinds(&with_species("Object", call), key);
        assert_ne!(k & K::OTHER, 0, "{call}: {k:#x}");
    }
}

#[test]
fn species_typed_array_makes_a_view() {
    for ctor in ["Uint8Array", "Float64Array"] {
        let k = kinds(&with_species(ctor, "map((x: number) => x)"), "map()");
        assert_ne!(k & K::VIEW, 0, "{ctor}: {k:#x}");
    }
}

#[test]
fn species_date_makes_a_date() {
    let k = kinds(&with_species("Date", "slice(1, 3)"), "slice()");
    assert_ne!(k & K::OTHER, 0, "{k:#x}");
}

#[test]
fn a_bound_realm_species_is_constructed() {
    let k = kinds(
        &with_species("Uint8Array.bind(null)", "map((x: number) => x)"),
        "map()",
    );
    assert_ne!(k & K::VIEW, 0, "{k:#x}");
}

#[test]
fn an_unknown_species_makes_an_unknown_value() {
    let src = "const U: any = (globalThis as any)[JSON.parse('\"Uint8Array\"')];\n\
               const a: any = [0, 1, 2, 3];\n\
               a.constructor = { [Symbol.species]: U };\n\
               const r: any = a.map((x: number) => x);\n\
               console.log(r);\n";
    assert_eq!(kinds(src, "map()") & K::OBJECTS, K::OBJECTS);
}

#[test]
fn a_species_on_the_prototype_chain_is_constructed() {
    let src = "const a: any = [0, 1, 2, 3];\n\
               const p: any = Object.create(Array.prototype);\n\
               p.constructor = { [Symbol.species]: Uint8Array };\n\
               Object.setPrototypeOf(a, p);\n\
               const r: any = a.slice(1, 3);\n\
               console.log(r);\n";
    assert_ne!(kinds(src, "slice()") & K::VIEW, 0);
}

#[test]
fn array_of_and_from_construct_their_receiver() {
    let of = "const r: any = Array.of.call(Date, 1, 2);\nconsole.log(r);\n";
    assert_ne!(kinds(of, "call()") & K::OTHER, 0);
    let from = "const r: any = Array.from.call(Object, [1, 2]);\nconsole.log(r);\n";
    assert_ne!(kinds(from, "call()") & K::OTHER, 0);
    let own = "const r: any = Array.from.call(Array, [1, 2]);\nconsole.log(r);\n";
    assert_eq!(kinds(own, "call()"), K::ARRAY);
}

/// ArraySpeciesCreate step 2: a receiver that is no Array gives an Array,
/// whatever its `constructor` holds.
#[test]
fn control_a_receiver_that_is_no_array_makes_an_array() {
    let plain = "const o: any = { length: 1, 0: 1, constructor: { [Symbol.species]: Uint8Array } };\n\
                 const r: any = Array.prototype.slice.call(o);\nconsole.log(r);\n";
    assert_eq!(kinds(plain, "call()"), K::ARRAY);
    let args = "function f(..._: any[]) { const a: any = arguments;\n\
                a.constructor = { [Symbol.species]: Uint8Array };\n\
                const r: any = Array.prototype.slice.call(a, 1);\nconsole.log(r); }\nf(1, 2);\n";
    assert_eq!(kinds(args, "call()"), K::ARRAY);
}

#[test]
fn a_program_species_is_constructed_as_before() {
    let src = "class M { length = 0; }\n\
               const a: any = [0, 1, 2, 3];\n\
               a.constructor = { [Symbol.species]: M };\n\
               const r: any = a.slice(1, 3);\n\
               console.log(r);\n";
    assert_ne!(kinds(src, "slice()") & K::OTHER, 0);
}

/// The control: without the rule the wrapper and the view are missing.
#[test]
fn sabotage_claims_an_array() {
    let s = Some("speciesrealm");
    assert_eq!(
        kinds_under(&with_species("Object", "slice(1, 3)"), "slice()", s),
        K::ARRAY
    );
    assert_eq!(
        kinds_under(
            &with_species("Uint8Array", "map((x: number) => x)"),
            "map()",
            s
        ),
        K::ARRAY
    );
}
