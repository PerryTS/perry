// The cases of a `switch` share one scope. A `case` that runs after the one that
// declares a binding reads its value, whatever the declaration holds; one that
// runs without it is in the dead zone.
const run = (name: string, f: (op: number, out: any[]) => void, ops = [0, 1]): void => {
  for (const op of ops) {
    const out: any[] = [];
    try { f(op, out); } catch (e: any) { out.push(e.name + ": " + e.message); }
    console.log(name, op, out.join());
  }
};
function collect(n: number): number[] { const res: number[] = []; for (let i = 0; i < n; i++) res.push(i * 2); return res; }

run("arrow, next", (op, out) => { switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: out.push(v(5)); } });
run("arrow, middle", (op, out) => { switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); default: out.push("default"); case 1: out.push(v(5)); } });
run("arrow, nested", (op, out) => { switch (op) { case 0: const v = (x: number): number => x + 1; switch (out.length) { case 0: out.push(v(4)); case 9: out.push(v(5)); } case 1: switch (op) { default: out.push(v(5)); } } });
run("arrow, loop", (op, out) => { for (const o of [0, op]) switch (o) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: out.push(v(5)); } });
run("arrow, closure", (op, out) => { let later: any; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: later = () => v(5); } out.push(later()); });
run("arrow, early", (op, out) => { let first: any; switch (op) { case 0: first = () => v(5); case 1: const v = (x: number): number => x + 1; out.push(v(4)); } if (first) out.push(first()); });
run("records, next", (op, out) => { switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: out.push(v[1].x); } });
run("records, middle", (op, out) => { switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); default: out.push("default"); case 1: out.push(v[1].x); } });
run("records, nested", (op, out) => { switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; switch (out.length) { case 0: out.push(v[0].x); case 9: out.push(v[1].x); } case 1: switch (op) { default: out.push(v[1].x); } } });
run("records, loop", (op, out) => { for (const o of [0, op]) switch (o) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: out.push(v[1].x); } });
run("records, closure", (op, out) => { let later: any; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: later = () => v[1].x; } out.push(later()); });
run("records, early", (op, out) => { let first: any; switch (op) { case 0: first = () => v[1].x; case 1: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); } if (first) out.push(first()); });
run("numbers, next", (op, out) => { switch (op) { case 0: const v = [10, 20, 30]; out.push(v[0]); case 1: out.push(v[1]); } }, [0]);
run("numbers, middle", (op, out) => { switch (op) { case 0: const v = [10, 20, 30]; out.push(v[0]); default: out.push("default"); case 1: out.push(v[1]); } }, [0]);
run("numbers, nested", (op, out) => { switch (op) { case 0: const v = [10, 20, 30]; switch (out.length) { case 0: out.push(v[0]); case 9: out.push(v[1]); } case 1: switch (op) { default: out.push(v[1]); } } }, [0]);
run("numbers, loop", (op, out) => { for (const o of [0, op]) switch (o) { case 0: const v = [10, 20, 30]; out.push(v[0]); case 1: out.push(v[1]); } }, [0]);
run("numbers, closure", (op, out) => { let later: any; switch (op) { case 0: const v = [10, 20, 30]; out.push(v[0]); case 1: later = () => v[1]; } out.push(later()); }, [0]);
run("numbers, early", (op, out) => { let first: any; switch (op) { case 0: first = () => v[1]; case 1: const v = [10, 20, 30]; out.push(v[0]); } if (first) out.push(first()); }, [0]);
run("object, next", (op, out) => { switch (op) { case 0: const v = { x: 1, y: 2 }; out.push(v.x); case 1: out.push(v.y); } });
run("object, middle", (op, out) => { switch (op) { case 0: const v = { x: 1, y: 2 }; out.push(v.x); default: out.push("default"); case 1: out.push(v.y); } });
run("object, nested", (op, out) => { switch (op) { case 0: const v = { x: 1, y: 2 }; switch (out.length) { case 0: out.push(v.x); case 9: out.push(v.y); } case 1: switch (op) { default: out.push(v.y); } } });
run("object, loop", (op, out) => { for (const o of [0, op]) switch (o) { case 0: const v = { x: 1, y: 2 }; out.push(v.x); case 1: out.push(v.y); } });
run("object, closure", (op, out) => { let later: any; switch (op) { case 0: const v = { x: 1, y: 2 }; out.push(v.x); case 1: later = () => v.y; } out.push(later()); });
run("object, early", (op, out) => { let first: any; switch (op) { case 0: first = () => v.y; case 1: const v = { x: 1, y: 2 }; out.push(v.x); } if (first) out.push(first()); });
run("text, next", (op, out) => { switch (op) { case 0: const v = "abc"; out.push(v); case 1: out.push(v.length); } });
run("text, middle", (op, out) => { switch (op) { case 0: const v = "abc"; out.push(v); default: out.push("default"); case 1: out.push(v.length); } });
run("text, nested", (op, out) => { switch (op) { case 0: const v = "abc"; switch (out.length) { case 0: out.push(v); case 9: out.push(v.length); } case 1: switch (op) { default: out.push(v.length); } } });
run("text, loop", (op, out) => { for (const o of [0, op]) switch (o) { case 0: const v = "abc"; out.push(v); case 1: out.push(v.length); } });
run("text, closure", (op, out) => { let later: any; switch (op) { case 0: const v = "abc"; out.push(v); case 1: later = () => v.length; } out.push(later()); });
run("text, early", (op, out) => { let first: any; switch (op) { case 0: first = () => v.length; case 1: const v = "abc"; out.push(v); } if (first) out.push(first()); });

// A binding that a later case writes.
run("arrow, written", (op, out) => { switch (op) { case 0: let v = (x: number): number => x + 1; out.push(v(4)); case 1: v = (x) => x * 2; out.push(v(5)); } });
run("records, written", (op, out) => { switch (op) { case 0: let v = [{ x: 1 }]; out.push(v[0].x); case 1: v = [{ x: 7 }]; out.push(v[0].x); } });
run("element", (op, out) => { switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; const first = v[0]; out.push(first.x); case 1: out.push(first.x + 1); } });
function nestedElement(op: number, out: any[]): void { const v = [{ x: 1 }, { x: 2 }]; switch (op) { case 0: const first = v[0]; out.push(first.x); case 1: out.push(first.x + 1); } }
run("element of an outer array", nestedElement);

// The result of a function that is copied into another array.
function copied(op: number, out: any[]): void { switch (op) { case 0: const got = collect(3); for (let j = 0; j < got.length; j++) out.push(got[j]); case 1: out.push(got.length); } }
function copiedAfterClosure(op: number, out: any[]): void { const size = () => got.length; const got = collect(3 + op); for (let j = 0; j < got.length; j++) out.push(got[j]); out.push(size()); }
run("copied", copied);
run("copied after a closure", copiedAfterClosure);

// A `var` outlives its block, and the head of a `for` is in scope in the body.
function varArrow(op: number, out: any[]): void { if (op === 0) { var v = (x: number): number => x + 1; out.push(v(4)); } out.push(v! === undefined ? "none" : v(5)); }
function varCopied(op: number, out: any[]): void { if (op === 0) { var got = collect(3); for (let j = 0; j < got.length; j++) out.push(got[j]); } out.push(got! === undefined ? "none" : got.length); }
function forHead(op: number, out: any[]): void { for (const limits = [{ n: 2 + op }]; out.length < limits[0].n; ) out.push(limits[0].n); }
function varAgain(op: number, out: any[]): void { switch (op) { case 0: var f = (x: number): number => x + 1; out.push(f(0)); case 1: out.push(f! === undefined ? "none" : f(1)); var f = (x: number): number => x + 5; out.push(f(0)); } }
run("var, arrow", varArrow);
run("var, declared again", varAgain);
run("var, copied", varCopied);
run("head of a for", forHead);

// A `var` with the name of a parameter is one binding in all blocks.
function parameterRecords(x: any): any { let g: any; { var x: any = [{ a: 1 }]; g = () => x[0].a; } { var x: any = [{ a: 2 }]; } return g(); }
function parameterArrow(x: any): any { let g: any; { var x: any = () => 1; g = () => x(); } { var x: any = () => 2; } return g(); }
run("var of a parameter", (op, out) => out.push(parameterRecords(op), parameterArrow(op)));

// The same in a function body, where the declaration is not in a callback.
function inFunction(op: number, out: any[]): void { switch (op) { case 0: const next = (x: number): number => x + 1; const rows = [{ x: 1 }, { x: 2 }]; out.push(next(4), rows[0].x); case 1: out.push(next(5), rows[1].x); } }
class Owner { base = 3; run(op: number, out: any[]): void { switch (op) { case 0: const add = (x: number): number => x + this.base; out.push(add(1)); case 1: out.push(add(2)); } } }
run("function", inFunction);
run("method", (op, out) => new Owner().run(op, out));
for (const op of [0]) { switch (op) { case 0: const next = (x: number): number => x + 1; console.log("module", next(4)); case 1 as number: console.log("module", next(5)); } }
