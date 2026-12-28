// Each evaluation of a `switch` makes new bindings for its cases. In a loop
// that suspends, a `case` must not read what an earlier iteration declared, and
// a closure keeps the binding of the iteration that made it.
const failure = (e: any): string => e.name + ": " + e.message;
const read = (f: () => any): string => { try { return String(f()); } catch (e) { return failure(e); } };
const readAll = (fs: (() => any)[]): string => fs.map(read).join("|");

function* genYields(ops: number[], out: any[]): any { for (const op of ops) { switch (op) { case 0: const n = 3; yield 1; out.push(n); break; default: yield 1; out.push(n); } } }
function* genSwitchOnly(ops: number[], out: any[]): any { for (const op of ops) { yield 1; switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } }
function* genCatch(ops: number[], out: any[]): any { for (const op of ops) { try { yield 1; throw new Error("e"); } catch (e) { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
function* genFinally(ops: number[], out: any[]): any { for (const op of ops) { try { yield 1; } finally { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
function* genInTry(ops: number[], out: any[]): any { for (const op of ops) { try { yield 1; switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } finally { out.push("f"); } } }
function* genLabeled(ops: number[], out: any[]): any { outer: for (const op of ops) { for (;;) { switch (op) { case 0: const n = 3; yield 1; out.push(n); continue outer; default: yield 1; out.push(n); continue outer; } } } }
function* genClosures(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { switch (op) { case 0: const n = fs.length; fs.push(() => n); yield 1; break; default: fs.push(() => n); yield 1; } } out.push(readAll(fs)); }
function* genClosuresSwitchOnly(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { yield 1; switch (op) { case 0: const n = fs.length; fs.push(() => n); break; default: fs.push(() => n); } } out.push(readAll(fs)); }
function* genClosuresWrite(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { switch (op) { case 0: let n = 10 * fs.length; fs.push(() => ++n); yield 1; n += 5; break; default: fs.push(() => ++n); yield 1; } } out.push(readAll(fs), readAll(fs)); }
function* genClosuresCatch(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { try { yield 1; throw new Error("e"); } catch (e) { switch (op) { case 0: const n = fs.length; fs.push(() => n); break; default: fs.push(() => n); } } } out.push(readAll(fs)); }
function* genClass(ops: number[], out: any[]): any { for (const op of ops) { yield 1; switch (op) { case 0: class Box { v = op + 5; } out.push(new Box().v); break; default: out.push(new Box().v); } } }

async function asyncAwaits(ops: number[], out: any[]): Promise<void> { for (const op of ops) { switch (op) { case 0: const n = 3; await 0; out.push(n); break; default: await 0; out.push(n); } } }
async function asyncSwitchOnly(ops: number[], out: any[]): Promise<void> { for (const op of ops) { await 0; switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } }
async function asyncCatch(ops: number[], out: any[]): Promise<void> { for (const op of ops) { try { await 0; throw new Error("e"); } catch (e) { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
async function asyncFinally(ops: number[], out: any[]): Promise<void> { for (const op of ops) { try { await 0; } finally { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
async function asyncClosures(ops: number[], out: any[]): Promise<void> { const fs: any[] = []; for (const op of ops) { switch (op) { case 0: const n = fs.length; fs.push(() => n); await 0; break; default: fs.push(() => n); await 0; } } out.push(readAll(fs)); }
async function asyncClosuresCatch(ops: number[], out: any[]): Promise<void> { const fs: any[] = []; for (const op of ops) { try { await 0; throw new Error("e"); } catch (e) { switch (op) { case 0: const n = fs.length; fs.push(() => n); break; default: fs.push(() => n); } } } out.push(readAll(fs)); }

async function* agYields(ops: number[], out: any[]): any { for (const op of ops) { switch (op) { case 0: const n = 3; yield 1; out.push(n); break; default: yield 1; out.push(n); } } }
async function* agSwitchOnly(ops: number[], out: any[]): any { for (const op of ops) { yield 1; switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } }
async function* agCatch(ops: number[], out: any[]): any { for (const op of ops) { try { yield 1; throw new Error("e"); } catch (e) { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
async function* agFinally(ops: number[], out: any[]): any { for (const op of ops) { try { yield 1; } finally { switch (op) { case 0: const n = 3; out.push(n); break; default: out.push(n); } } } }
async function* agClosures(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { switch (op) { case 0: const n = fs.length; fs.push(() => n); yield 1; break; default: fs.push(() => n); yield 1; } } out.push(readAll(fs)); }
async function* agClosuresSwitchOnly(ops: number[], out: any[]): any { const fs: any[] = []; for (const op of ops) { yield 1; switch (op) { case 0: const n = fs.length; fs.push(() => n); break; default: fs.push(() => n); } } out.push(readAll(fs)); }

const orders = [[0, 0, 1], [1, 0], [0, 0]];
for (const f of [genYields, genSwitchOnly, genCatch, genFinally, genInTry, genLabeled, genClosures, genClosuresSwitchOnly, genClosuresWrite, genClosuresCatch, genClass]) for (const ops of orders) {
  const out: any[] = [];
  try { for (const _ of f(ops, out)); } catch (e) { out.push(failure(e)); }
  console.log(f.name, ops.join(""), out.join());
}
async function main(): Promise<void> {
  for (const f of [asyncAwaits, asyncSwitchOnly, asyncCatch, asyncFinally, asyncClosures, asyncClosuresCatch]) for (const ops of orders) {
    const out: any[] = [];
    try { await f(ops, out); } catch (e) { out.push(failure(e)); }
    console.log(f.name, ops.join(""), out.join());
  }
  for (const f of [agYields, agSwitchOnly, agCatch, agFinally, agClosures, agClosuresSwitchOnly]) for (const ops of orders) {
    const out: any[] = [];
    try { for await (const _ of f(ops, out)); } catch (e) { out.push(failure(e)); }
    console.log(f.name, ops.join(""), out.join());
  }
}
main();
