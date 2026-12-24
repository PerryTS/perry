// @ts-nocheck
// Sloppy code copies a block's plain function into a `var` of its name (Annex
// B). A generator or an async function stays in its block. A `.cts` file is
// sloppy code.
const show = (name, f) => console.log(name, f());
show("generator", () => { var b = "v"; { function* b() { yield 1; } } return typeof b; });
show("recursive", () => { var b = "v"; { function* b(k) { yield k; if (k) yield* b(k - 1); } b(1); } return typeof b; });
show("captures", () => { let z = 1; var b = "v"; { function* b() { yield z; } b(); } return typeof b; });
show("async generator", () => { var b = "v"; { async function* b() { yield 1; } } return typeof b; });
show("async function", () => { var b = "v"; { async function b() {} } return typeof b; });
show("no var", () => { { function* b() { yield 1; } async function c() {} } return typeof b + typeof c; });
show("if", () => { var b = "v"; if (b) { function* b() { yield 1; } } return typeof b; });
show("switch", () => { var b = "v"; switch (1) { case 1: function* b() { yield 1; } } return typeof b; });
show("outer", () => { const b = "o"; return (() => { { function* b() { yield 1; } } return typeof b; })(); });
show("plain", () => { var b = "v"; { function b() {} } return typeof b; });
show("plain, no var", () => { { function b() {} } return typeof b; });
show("plain, then generator", () => { { function b() { return "plain"; } } { function* b() { yield 1; } } return b(); });
show("plain, then async", () => { { function b() { return "plain"; } } { async function b() {} } return b(); });
{ function* top() { yield 1; } async function top2() {} function top3() {} }
console.log(typeof top, typeof top2, typeof top3);
