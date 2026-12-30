#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

#[test]
fn typed_base_array_call_observes_instance_prototype_change() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &["--no-cache"],
        r#"
class Base {
  scale: number;
  constructor(n: number) { this.scale = n; }
  step(x: number) { return x * this.scale + 1; }
}
class Derived extends Base { step(x: number) { return x * this.scale + 2; } }
function callAt(xs: Base[], index: number) { return xs[index].step(3); }
const xs: Base[] = [new Base(2), new Derived(4)];
callAt(xs, 0);
Object.setPrototypeOf(xs[0], { step(x: number) { return this.scale + x + 400; } });
console.log('edge', callAt(xs, 0));
"#,
    );
    assert_eq!(stdout, "edge 405\n");
}
