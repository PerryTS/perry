//! `class X extends ReadableStream | WritableStream | TransformStream`: the
//! runtime reads the callbacks off the argument objects and calls them. The
//! parents have no summary, so the solver must hand every `super` argument to
//! unknown code, on each route: no constructor, `super(...args)`, `super(x)`.
//! Without that the callback bodies count as never run.
use super::*;

const ROUTES: [(&str, &str); 3] = [
    ("implicit", ""),
    ("spread", "constructor(...args: any[]) { super(...args); }"),
    ("direct", "constructor(options: any) { super(options); }"),
];

/// Each callback reads its own key off its own parameter. The runtime is the
/// only caller, so the read is reached only through the `super` argument.
fn callbacks_run(parent: &str, callbacks: &str, keys: &[&str]) {
    for (route, ctor) in ROUTES {
        let pf = facts(&format!(
            "class Child extends {parent} {{ {ctor} }}\n\
             function options() {{ return {{ {callbacks} }}; }}\n\
             console.log(new Child(options()));\n"
        ));
        for key in keys {
            let read = pf.sites.iter().find(|s| s.key == *key);
            assert!(
                read.is_some_and(|s| s.top),
                "{parent} {route}: .{key} must read an unknown parameter: {read:?}"
            );
        }
    }
}

#[test]
fn a_readable_subclass_runs_its_callbacks() {
    callbacks_run(
        "ReadableStream",
        "start(c: any) { console.log(c.inStart); },
         pull(c: any) { console.log(c.inPull); },
         cancel(reason: any) { console.log(reason.inCancel); },",
        &["inStart", "inPull", "inCancel"],
    );
}

#[test]
fn a_writable_subclass_runs_its_callbacks() {
    callbacks_run(
        "WritableStream",
        "start(c: any) { console.log(c.inStart); },
         write(chunk: any, c: any) { console.log(chunk.inWrite, c.inWriteController); },
         abort(reason: any) { console.log(reason.inAbort); },",
        &["inStart", "inWrite", "inWriteController", "inAbort"],
    );
}

#[test]
fn a_transform_subclass_runs_its_callbacks() {
    callbacks_run(
        "TransformStream",
        "start(c: any) { console.log(c.inStart); },
         transform(chunk: any, c: any) { console.log(chunk.inTransform, c.inTransformController); },
         flush(c: any) { console.log(c.inFlush); },",
        &["inStart", "inTransform", "inTransformController", "inFlush"],
    );
}
