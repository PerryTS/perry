// The cases of a `switch` share one scope. A `case` that runs without the
// declaration of an earlier `case` reads a binding in its dead zone, also when
// a `yield` or an `await` splits the `switch`.
class Point { x = 2; get(): number { return this.x; } }

const failure = (e: any): string => e.name + ": " + e.message;

function drain(g: Generator<any, any, any>): string {
  const out: string[] = [];
  try {
    for (let r = g.next(); ; r = g.next("sent")) {
      out.push(String(r.value));
      if (r.done) return out.join(",");
    }
  } catch (e) {
    return [...out, failure(e), "then " + JSON.stringify(g.next())].join(",");
  }
}

function* constNumber(op: number): any { yield 0; switch (op) { case 0: const n = 3; yield n; break; default: yield n; } }
function* constString(op: number): any { yield 0; switch (op) { case 0: const s = "abc"; yield s; break; default: yield s.length; } }
function* constArray(op: number): any { yield 0; switch (op) { case 0: const a = [10, 20, 30]; yield a[0]; break; default: yield a[0]; } }
function* constObject(op: number): any { yield 0; switch (op) { case 0: const p = new Point(); yield p.get(); break; default: yield p.get(); } }
function* constFunction(op: number): any { yield 0; switch (op) { case 0: const f = () => 7; yield f(); break; default: yield f(); } }
function* pattern(op: number): any { yield 0; switch (op) { case 0: const { u, v } = { u: 1, v: 2 }; yield u + v; break; default: yield v; } }
function* letNumber(op: number): any { yield 0; switch (op) { case 0: let n = 3; n += 1; yield n; break; default: yield n; } }
function* letNoValue(op: number): any { yield 0; switch (op) { case 0: let n: any; yield n; default: yield n; } }
function* classDeclaration(op: number): any { yield 0; switch (op) { case 0: class Box { v = 5; } yield new Box().v; break; default: yield new Box().v; } }
function* typeOf(op: number): any { yield 0; switch (op) { case 0: const n = 3; yield typeof n; break; default: yield typeof n; } }
function* write(op: number): any { yield 0; switch (op) { case 0: let n = 3; yield n; break; default: n = 4; yield "written"; } }
function* update(op: number): any { yield 0; switch (op) { case 0: let n = 3; yield n; break; default: n++; yield "updated"; } }
function* sentValue(op: number): any { yield 0; switch (op) { case 0: const n = yield 1; yield n; break; default: yield n; } }
function* fallsThrough(op: number): any { yield 0; switch (op) { case 0: const n = 3; yield n; case 1: yield 1; default: yield n * 2; } }
function* readAfterYield(op: number): any { switch (op) { case 0: const n = 3; yield n; break; default: yield 1; yield n; } }
function* oneState(op: number): any { yield 0; switch (op) { case 0: const n = 3; return n; default: return n; } }
function* captured(op: number): any { yield 0; switch (op) { case 0: const n = 3; yield (() => n)(); break; default: yield (() => n)(); } }
function* delegated(op: number): any { yield 0; switch (op) { case 0: const a = [1, 2]; yield* a; break; default: yield* a; } }
// A function declaration is initialized when the `switch` is entered.
function* functionDeclaration(op: number): any { yield 0; switch (op) { case 0: function f() { return 7; } yield f(); break; default: yield f(); } }

// Each entry to the `switch` starts a new dead zone.
function* loop(ops: number[]): any { for (const op of ops) { switch (op) { case 0: const n = 3; yield n; break; default: yield n; } } }
function* loopOneState(ops: number[]): any { for (const op of ops) { yield op; switch (op) { case 0: const n = 3; ops.push(n); break; default: ops.push(n); } } }
function* whileLoop(ops: number[]): any { let i = 0; while (i < ops.length) { switch (ops[i++]) { case 0: const n = 3; yield n; break; default: yield n; } } }
function* forLoop(ops: number[]): any { let i = 0; for (;;) { switch (ops[i++]) { case 0: const n = 3; yield n; break; default: yield n; } } }
function* doWhileLoop(ops: number[]): any { let i = 0; do { switch (ops[i++]) { case 0: const n = 3; yield n; break; default: yield n; } } while (i < ops.length); }

function* caught(op: number): any {
  try { switch (op) { case 0: const n = 3; yield n; break; default: yield n; } } catch (e) { yield failure(e); } finally { yield "finally"; }
  yield "end";
}
function* tryInCase(op: number): any {
  switch (op) { case 0: const n = 3; yield n; break; default: try { yield n; } catch (e) { yield failure(e); } yield "end"; }
}
function* finallyReads(op: number): any {
  switch (op) { case 0: const n = 3; yield n; break; default: try { yield 1; } finally { yield n; } }
}
function* finallyDeclares(op: number): any {
  try { yield 1; } finally { switch (op) { case 0: const n = 3; yield n; break; default: yield n; } }
}
class Owner { base = 4; *steps(op: number): any { yield 0; switch (op) { case 0: const n = this.base; yield n; break; default: yield n; } } }

const generators: [string, (op: number) => Generator<any, any, any>][] = [
  ["constNumber", constNumber], ["constString", constString], ["constArray", constArray], ["constObject", constObject],
  ["constFunction", constFunction], ["pattern", pattern], ["letNumber", letNumber], ["letNoValue", letNoValue],
  ["classDeclaration", classDeclaration], ["typeOf", typeOf], ["write", write], ["update", update], ["sentValue", sentValue],
  ["fallsThrough", fallsThrough], ["readAfterYield", readAfterYield], ["oneState", oneState], ["captured", captured],
  ["delegated", delegated], ["functionDeclaration", functionDeclaration], ["finallyDeclares", finallyDeclares],
  ["caught", caught], ["tryInCase", tryInCase], ["finallyReads", finallyReads], ["method", (op) => new Owner().steps(op)],
];
for (const [name, make] of generators) for (const op of [0, 1, 2]) console.log(name, op, drain(make(op)));
console.log("loop", drain(loop([0, 0, 1])), drain(loop([1, 0])));
console.log("loopOneState", drain(loopOneState([0])), drain(loopOneState([1])));
console.log("whileLoop", drain(whileLoop([0, 0, 1])), drain(whileLoop([1, 0])));
console.log("forLoop", drain(forLoop([0, 0, 1])), drain(forLoop([1, 0])));
console.log("doWhileLoop", drain(doWhileLoop([0, 0, 1])), drain(doWhileLoop([1, 0])));

// Two generators of one function have a dead zone each.
const first = constNumber(0), second = constNumber(1);
first.next(); second.next();
console.log("two", first.next().value, drain(second), first.next().done);

// `throw()` and `return()` resume into the same bindings.
const thrown = tryInCase(0); thrown.next();
try { thrown.throw(new Error("sent")); } catch (e) { console.log("throw", failure(e)); }
const returned = finallyReads(1); returned.next();
try { console.log("return", returned.return("r")); } catch (e) { console.log("return", failure(e)); }
for (const op of [0, 1]) {
  const closing = finallyDeclares(op); closing.next();
  try { console.log("return into finally", op, closing.return("r").value, closing.next().value); } catch (e) { console.log("return into finally", op, failure(e)); }
}

async function asyncNumber(op: number): Promise<any> { await 0; switch (op) { case 0: const n = 3; await 0; return n; default: await 0; return n; } }
async function asyncArray(op: number): Promise<any> { await 0; switch (op) { case 0: const a = [10, 20, 30]; await 0; return a[0]; default: await 0; return a[0]; } }
async function asyncObject(op: number): Promise<any> { await 0; switch (op) { case 0: const p = new Point(); await 0; return p.get(); default: await 0; return p.get(); } }
async function asyncLoop(op: number): Promise<any> { let out = ""; for (const o of [0, op]) { await 0; switch (o) { case 0: const n = 3; await 0; out += n; break; default: await 0; out += n; } } return out; }
async function* asyncGenerator(op: number): any { yield 0; switch (op) { case 0: const a = [10, 20, 30]; yield a[0]; break; default: yield a[0]; } }
async function lastValue(op: number): Promise<any> { let last: any; for await (const v of asyncGenerator(op)) last = v; return last; }

async function main(): Promise<void> {
  const functions: [string, (op: number) => Promise<any>][] = [
    ["asyncNumber", asyncNumber], ["asyncArray", asyncArray], ["asyncObject", asyncObject], ["asyncLoop", asyncLoop], ["asyncGenerator", lastValue],
  ];
  for (const [name, run] of functions) for (const op of [0, 1]) {
    try { console.log(name, op, String(await run(op))); } catch (e) { console.log(name, op, failure(e)); }
  }
}
main();
