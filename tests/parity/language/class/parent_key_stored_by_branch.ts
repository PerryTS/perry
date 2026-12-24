// @ts-nocheck
// A parent stores one of two keys, and the subclass does not open with a super() statement: each field keeps its own value.
class P { constructor(a) { if (a > 2) { this.big = a; } else { this.small = a; } } }
class Arrow extends P { constructor(a) { const s = () => { super(a); }; s(); this.r = 1; } all() { return this.r + "," + this.big + "," + this.small; } }
class Callback extends P { constructor(a) { [a].forEach((n) => { super(n); }); this.r = 1; } all() { return this.r + "," + this.big + "," + this.small; } }
class Branch extends P { constructor(a) { if (a) { super(a); } else { super(9); } this.r = 1; } all() { return this.r + "," + this.big + "," + this.small; } }
class Try extends P { constructor(a) { try { super(a); } finally { } this.r = 1; } all() { return this.r + "," + this.big + "," + this.small; } }
class NoKey extends P { constructor(a) { const s = () => { super(a); }; s(); } }
class Direct extends P { constructor(a) { super(a); this.r = 1; } all() { return this.r + "," + this.big + "," + this.small; } }
class Once { constructor(a) { if (a > 2) { this.big = a; } } }
class OnceArrow extends Once { constructor(a) { const s = () => { super(a); }; s(); this.r = 1; this.q = this.r + 1; } }
// The object stays in the function: reads, then stores and updates of a present and of an absent key.
function arrow(a) { const o = new Arrow(a); return o.r + "," + o.big + "," + o.small; }
function callback(a) { const o = new Callback(a); return o.r + "," + o.big + "," + o.small; }
function branch(a) { const o = new Branch(a); return o.r + "," + o.big + "," + o.small; }
function tried(a) { const o = new Try(a); return o.r + "," + o.big + "," + o.small; }
function noKey(a) { const o = new NoKey(a); return o.big + "," + o.small; }
function direct(a) { const o = new Direct(a); return o.r + "," + o.big + "," + o.small; }
function once(a) { const o = new OnceArrow(a); return o.r + "," + o.q + "," + o.big; }
function arrowStores(a) { const o = new Arrow(a); o.r += 1; o.big = 20; o.r++; o.small = 30; o.big += 1; return o.r + "," + o.big + "," + o.small + JSON.stringify(o); }
function branchStores(a) { const o = new Branch(a); o.r += 1; o.big = 20; o.r++; o.small = 30; o.big += 1; return o.r + "," + o.big + "," + o.small + JSON.stringify(o); }
function tryStores(a) { const o = new Try(a); o.r += 1; o.big = 20; o.r++; o.small = 30; o.big += 1; return o.r + "," + o.big + "," + o.small + JSON.stringify(o); }
function noKeyStores(a) { const o = new NoKey(a); o.big = 20; o.small = 30; o.big += 1; return o.big + "," + o.small + JSON.stringify(o); }
function onceStores(a) { const o = new OnceArrow(a); o.q += 5; o.big = 20; o.r = 7; return o.r + "," + o.q + "," + o.big + JSON.stringify(o); }
for (const f of [arrow, callback, branch, tried, noKey, direct, once, arrowStores, branchStores, tryStores, noKeyStores, onceStores]) console.log(f.name, f(5), f(1));
// The object leaves the function.
for (const C of [Arrow, Callback, Branch, Try, Direct]) for (const a of [5, 1]) { const o = new C(a); console.log(C.name, o.all(), JSON.stringify(o)); o.r += 1; o.big = 20; console.log(o.all(), Object.keys(o).join()); }
export {};
