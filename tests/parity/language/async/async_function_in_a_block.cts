// An async function declared in a block stays in the block, in sloppy code (a
// `.cts` file) as in strict code. Only a plain function gets a `var` of its name.
const t = async (n, f) => { try { console.log(n, await f()); } catch (e) { console.log(n, "THROW", e.name, e.message); } };
(async () => {
await t("after", () => { { async function b() { return 1; } } return typeof b; });
await t("call after", () => { { async function b() { return 1; } } return b(); });
await t("if after", () => { if (true) { async function b() { return 1; } } return b(); });
await t("closure before", () => { const g = () => b(); { async function b() { return 1; } } return g(); });
await t("inside", async () => { { const r = b(1); async function b(n) { return n ? b(n - 1) : "end"; } return r; } });
await t("closure in block", async () => { let g; { g = () => b(1); async function b(n) { return n ? b(n - 1) : "end"; } } return g(); });
await t("loop", async () => { const o = []; for (let i = 0; i < 2; i++) { async function b(n) { return n ? b(n - 1) : i; } o.push(b); } return (await Promise.all(o.map(f => f(1)))).join(); });
await t("two blocks", async () => { let r = ""; { async function b() { return "1"; } r += await b(); } { async function b() { return "2"; } r += await b(); } return r; });
await t("var kept", () => { var b = "v"; { async function b() {} } return b; });
await t("outer fn", () => { function b() { return "outer"; } { async function b() {} } return b(); });
await t("outer scope", () => { const b = "o"; return (() => { { async function b() {} } return b; })(); });
await t("mixed", () => { { function b() { return "plain"; } } { async function b() {} } return b(); });
await t("mixed2", () => { { async function b() {} } { function b() { return "plain"; } } return b(); });
await t("try", () => { try { async function b() { return 3; } } catch {} return typeof b; });
await t("switch", () => { switch (0) { case 0: async function b() { return 3; } } return typeof b; });
await t("arguments", () => (function (b) { { async function b() {} } return b; })("p"));
})();
{ async function top() { return "top"; } globalThis.keep = top; }
if (true) { async function top2() { return "top2"; } }
console.log(typeof top, typeof top2, typeof globalThis.top, "top2" in globalThis);
module.exports = {};
