// A function declaration that reads `this` takes the receiver of the call.
function decl(this: any) { return this === undefined ? "none" : this.x; }
function add(this: any, a: number, b: number, c: number, d: number) { return this.x + a + b + c + d; }
function rest(this: any, ...r: number[]) { return this.x + ":" + r.length; }
function viaArrow(this: any) { const f = () => this.x; return f(); }
function* gen(this: any) { yield this.x; yield this.x + 1; }
function set(this: any, v: number) { this.x = v; }
function inner(this: any) { return this === undefined; }
function callsPlain(this: any) { return [inner(), decl(), this.x].join(); }
const o: any = { x: 1, f: decl };
o.add = add; o.rest = rest; o.viaArrow = viaArrow; o.gen = gen; o.set = set; o.callsPlain = callsPlain;
console.log(o.f(), o["f"](), o?.f(), decl());
console.log(o.add(1, 2, 3, 4), o.rest(1, 2), o.viaArrow(), [...o.gen()].join());
o.set(7);
console.log(o.x, o.callsPlain(), decl.call({ x: 2 }), decl.apply({ x: 3 }), decl.bind({ x: 4 })());
const detached = o.f;
console.log(detached(), Object.create({ m: decl, x: 9 }).m());
