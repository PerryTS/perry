//! The head of `for (t of ..)` / `for (t in ..)` under parentheses or a
//! TypeScript assertion is the target it wraps.

fn lower(source: &str) -> String {
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.ts").expect("source lowers");
    format!("{:?} {:?}", hir.init, hir.functions)
}

#[test]
fn a_wrapped_head_is_the_target_it_wraps() {
    // Each pair has the target at the same place of the source.
    for (wrapped, plain) in [
        ("T!", "T "),
        ("(T!)", " T  "),
        ("(T as any)", " T        "),
        ("(T satisfies any)", " T               "),
        ("(<any>T)", "      T "),
        ("((T as any)!)", "  T          "),
    ] {
        for target in ["x", "o.a", "o[k]", "o.b.c"] {
            for of in ["of", "in"] {
                let source = |head: &str| {
                    let head = head.replace('T', target);
                    format!(
                        "let x: any, k: any = 'q'; const o: any = {{ b: {{}} }}, l: any = [1];\n\
                         for ({head} {of} l) {{ console.log(x, o); }}\n\
                         function f(x: any) {{ for ({head} {of} l) {{ console.log(x, o); }} return () => x; }}\n\
                         console.log(f(1));"
                    )
                };
                assert_eq!(
                    lower(&source(wrapped)),
                    lower(&source(plain)),
                    "for ({wrapped} {of} ..), T = {target}"
                );
            }
        }
    }
}
