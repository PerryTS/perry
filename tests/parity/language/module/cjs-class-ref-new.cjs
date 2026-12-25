// R-CLASS-REF-NEW / R-CLASS-REF-EXTENDS (CJSGAP C2 = B, C4): `new X()` and
// `class D extends X` where X reads `require(S).K` of a compiled CommonJS
// module construct K's class directly only while X holds that class; every
// other value (a replaced or accessor export, a Proxy, a bound function, a
// later evaluation after a reload) behaves as in Node.
const { Vec, Ret, Point, Cap } = require('./fixtures/cjs_class_ref/lib.cjs');
const lib = require('./fixtures/cjs_class_ref/lib.cjs');

const v = new Vec(3).push(1).push(2);
console.log(v.size(), v.cap, v.target, v.describe(), v instanceof Vec, v instanceof lib.Vec);
const w = new lib.Vec();
console.log(w.cap, w.target, Vec.KIND, Vec.make().cap, Object.getPrototypeOf(w) === Vec.prototype);
console.log(JSON.stringify(new Ret(7)), JSON.stringify(new Ret(0)), new Ret(0) instanceof Ret);
console.log(new Point(1, 2).sum(), Point.origin, Point.blocks, new lib.Point(3, 4).sum());
console.log(new Cap().id, new Cap().id, new lib.Cap().id);
console.log(typeof new Vec(() => 1).cap, new Vec(...[9]).cap);
const r = Reflect.construct(Vec, [4]);
console.log(r.cap, r.target);

function local() {
  const { Vec: V2 } = require('./fixtures/cjs_class_ref/lib.cjs');
  const ns = require('./fixtures/cjs_class_ref/lib.cjs');
  return [new V2(6).cap, new ns.Vec(7).cap, new ns.Point(1, 1).sum()].join(',');
}
console.log(local());

// The export is replaced after the destructure: the destructured binding keeps
// the class, the namespace read sees the replacement.
const Original = lib.Vec;
lib.Vec = function Fake(n) { this.fake = n; };
console.log(new Vec(1).cap, JSON.stringify(new lib.Vec(2)), new lib.Vec(2) instanceof Original);
lib.Vec = Vec.bind(null, 8);
const bound = new lib.Vec();
console.log(bound.cap, bound instanceof Vec, bound.target);
lib.Vec = new Proxy(Vec, { construct(t, args) { return { proxied: args.length }; } });
console.log(JSON.stringify(new lib.Vec(1, 2)));
let reads = 0;
Object.defineProperty(lib, 'Vec', { configurable: true, get() { reads++; return Point; } });
const viaGetter = new lib.Vec(5, 6);
console.log(reads, viaGetter.sum(), viaGetter instanceof Point);
Object.defineProperty(lib, 'Vec', { value: Original, writable: true, configurable: true });

// A second evaluation after a cache deletion: its classes are fresh objects.
const p = require.resolve('./fixtures/cjs_class_ref/lib.cjs');
delete require.cache[p];
const lib2 = require('./fixtures/cjs_class_ref/lib.cjs');
const x1 = new lib2.Vec(1);
const { Vec: Vec2 } = lib2;
const x2 = new Vec2(2);
console.log(lib2.loads, x1 instanceof lib2.Vec, x2 instanceof Vec2, x1.cap + x2.cap);
console.log(new lib2.Cap().id, new Cap().id);

// A cycle: the destructure runs before the class exists.
const cyc = require('./fixtures/cjs_class_ref/cyc_a.cjs');
console.log(cyc.fromB, cyc.late());

// Subclass across modules (R-CLASS-REF-EXTENDS).
const { D } = require('./fixtures/cjs_class_ref/sub.cjs');
const { Base } = require('./fixtures/cjs_class_ref/base.cjs');
const d = new D(5);
console.log(d.a, d.b, d.d, d.nt, d.m(), D.s(), D.staticField, d instanceof Base, d instanceof D);
class E extends Base { constructor() { super(1, 2); } m() { return 'E>' + super.m(); } }
console.log(new E().m(), new E().nt, E.staticField, new E() instanceof Base);

// The export is replaced before the subclass is declared: its parent is the
// replacement.
const { D2, Other } = require('./fixtures/cjs_class_ref/sub2.cjs');
const d2 = new D2(4);
console.log(d2.other, d2.d2, d2.m(), d2 instanceof Other, d2 instanceof Base, Object.getPrototypeOf(D2) === Other);

// A reload of the parent module: the subclass keeps the first evaluation.
const bp = require.resolve('./fixtures/cjs_class_ref/base.cjs');
delete require.cache[bp];
const base2 = require('./fixtures/cjs_class_ref/base.cjs');
console.log(new D(1) instanceof Base, Object.getPrototypeOf(D) === Base, new base2.Base(2, 3).b);
