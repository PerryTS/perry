//! Regression test for #5925: an await inside a comma-sequence was hoisted
//! above the containing statement, so the awaited operand evaluated BEFORE
//! the sequence's earlier operands ran. The minified shape
//! `this.l = new L, this.p = await this.l.start()` then read `this.l`'s
//! pre-assignment value (`null`) and threw
//! "Cannot read properties of null (reading 'start')" — while node prints
//! the awaited result. Minifiers comma-fold consecutive statements, so any
//! `const x = new X(); const y = await x.m();` pair in bundled async code
//! hits this.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// The #5925 shape: assignment comma-chained with an await whose receiver is
/// the just-assigned field. Pre-fix: "ERR TypeError: Cannot read properties
/// of null (reading 'start')".
#[test]
fn seq_assignment_runs_before_awaited_receiver_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
class Listener {
  async start() {
    return 42;
  }
}

class Flow {
  authCodeListener: any = null;
  port: any = null;

  async go() {
    this.authCodeListener = new Listener, this.port = await this.authCodeListener.start();
    return this.port;
  }
}

const f = new Flow();
f.go()
  .then((v) => console.log("GOT", v))
  .catch((e) => console.log("ERR", String(e)));
"#,
    );
    assert!(
        stdout.contains("GOT 42"),
        "sequence operand must run before the awaited receiver is read\nstdout:\n{stdout}"
    );
}

/// Sequences in let-init and return position, and awaits in an EARLIER
/// operand: all operands must still run in evaluation order.
#[test]
fn seq_await_order_let_return_and_early_operand() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
const order: string[] = [];

async function tag(name: string, v: number) {
  order.push(name);
  return v;
}

let sink = 0;

async function letInit() {
  // let-init position: seq's first operand must run before the awaited call
  let x = (sink = 7, await tag("after-sink", sink + 1));
  return x;
}

async function returnPos() {
  // return position, await in the EARLIER operand too
  return (await tag("first", 1), sink = 9, await tag("second", sink + 1));
}

async function main() {
  const a = await letInit();
  console.log("LET", a, "sink", sink);
  const b = await returnPos();
  console.log("RET", b, "sink", sink);
  console.log("ORDER", order.join(","));
}

main().catch((e) => console.log("ERR", String(e)));
"#,
    );
    assert!(
        stdout.contains("LET 8 sink 7"),
        "let-init sequence must assign before the await\nstdout:\n{stdout}"
    );
    assert!(
        stdout.contains("RET 10 sink 9"),
        "return-position sequence must evaluate operands in order\nstdout:\n{stdout}"
    );
    assert!(
        stdout.contains("ORDER after-sink,first,second"),
        "awaits must run in source evaluation order\nstdout:\n{stdout}"
    );
}
