// A sloppy function that reads `arguments` only as `.length` and `[literal]`
// takes the arguments themselves; every other use needs the object. Both
// answer alike.
const out: string[] = [];
const log = (name: string, ...v: unknown[]) => out.push(name + ": " + v.map((x) => typeof x === "object" && x !== null ? JSON.stringify(x) : String(x)).join(" "));
const args = (...v: any[]) => v;

function merge(this: any) {
  const a = arguments.length > 0 && arguments[0] !== undefined ? arguments[0] : { fresh: true };
  const b = arguments.length > 1 ? arguments[1] : undefined;
  return b ? [a, b] : [a];
}
const m: any = merge;
log("counts", m(), m(undefined), m({ x: 1 }), m({ x: 1 }, { y: 2 }), m(1, 2, 3, 4, 5, 6, 7, 8, 9, 10));
log("nested", m(m(1, 2), m(m(3, 4), 5)));
log("indirect", [7, 8].map(m), Reflect.apply(m, null, [1, 2]), m.call(null, 3, 4), m.apply(null, args(5, 6)), m.bind(null, 9)(8), m(...args(1, 2, 3)));

function wide(this: any) { return [arguments[7], arguments[0], arguments.length]; }
const w: any = wide;
log("last value", w(0, 1, 2, 3, 4, 5, 6, 7), w(0, 1, 2, 3, 4, 5, 6, 7, 8, 9), w(1));
function wider(this: any) { return [arguments[8], arguments[0], arguments.length]; }
const wd: any = wider;
log("past the values", wd(0, 1, 2, 3, 4, 5, 6, 7, 8), wd(0));

function named(a: any, b?: any) { return [a, b, arguments[0], arguments[1], arguments[2], arguments.length]; }
const n: any = named;
log("named", n(1), n(1, 2), n(1, 2, 3), n());
function written(a: any) { a = "new"; return [a, arguments[0], arguments.length]; }
log("mapped write", (written as any)("old"), (written as any)());
function writes(a: any) { arguments[0] = "set"; return [a, arguments[0]]; }
log("element write", (writes as any)("old"), (writes as any)());
function grown(a: any) { (arguments as any).length = 7; return [arguments.length, arguments[0]]; }
log("length write", (grown as any)(1));
function removed(a: any) { delete arguments[0]; return [a, arguments[0], arguments.length]; }
log("delete", (removed as any)(1, 2));
function invoked(this: any) { return arguments[0](); }
log("element call", (invoked as any)(function (this: any) { return this.length + ":" + this[1]; }, "second"));

function receiver(this: any) { return [this === globalThis ? "global" : typeof this + this.tag, arguments[0], arguments.length]; }
const r: any = receiver;
log("receiver", r(1), r.call({ tag: "t" }, 2, 3), r.call(5, 6), ({ tag: "o", r } as any).r(7));
function made(this: any) { this.first = arguments[0]; this.n = arguments.length; }
log("new", new (made as any)(4, 5), new (made as any)(), Reflect.construct(made, [6]));

function boxed(a: any) {
  const bump = () => { a = { ...a, n: a.n + 1 }; return a; };
  bump();
  return [bump(), a.n];
}
log("captured parameter", (boxed as any)({ n: 1 }));
function arrow(this: any) { return [(() => arguments[0])(), (() => arguments.length)(), arguments[1]]; }
log("arrow", (arrow as any)(1, 2, 3), (arrow as any)());
function iterated(this: any) { let s = 0; for (const v of arguments as any) s += v; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
log("iteration", (iterated as any)(1, 2, 3), (iterated as any)());
function forwarded(this: any) { return [m.apply(this, arguments), m(...(arguments as any)), arguments[0]]; }
log("forwarded", (forwarded as any)(1, 2), (forwarded as any)());
function kept(this: any) { return arguments; }
log("escape", Object.keys((kept as any)(1, 2)), (kept as any)(1, 2).callee === kept);
function defaults(a: any, b: any = arguments.length > 1 ? "given" : arguments[0]) { return [a, b]; }
log("default", (defaults as any)(1), (defaults as any)(1, undefined), (defaults as any)(1, 2));
const expr: any = function (this: any) { return [arguments[1], arguments[0], arguments.length]; };
log("expression", expr(1, 2), expr(), [1].map(expr).length);
function recursive(this: any): any { return arguments[0] <= 0 ? [arguments[1], arguments.length] : (recursive as any)(arguments[0] - 1, arguments[1] + 1, 0); }
log("recursion", (recursive as any)(5, 0));

// Values survive collections, also as the only reference to their object.
let junk: any;
function churn(this: any) {
  for (let i = 0; i < 2000; i++) junk = { i, s: "x" + i };
  return [arguments[0].v, arguments[1], arguments[2].length, arguments.length];
}
for (let i = 0; i < 30; i++) {
  const got = (churn as any)({ v: "o" + i }, "s" + i, [i, i, i]);
  if (got.join() !== `o${i},s${i},3,3`) log("lost", got);
}

// An index the call did not pass.
function second(this: any) { return arguments[1]; }
log("not passed", (second as any)(), (second as any)("a"), (second as any)("a", "b"), [1].map(second as any)[0]);

function frame(this: any) { return new Error(arguments[0]).stack!.split("\n").filter((l) => l.includes("frame")).length; }
log("stack", (frame as any)("e"), (frame as any)("e", 1));
console.log(out.join("\n"));
