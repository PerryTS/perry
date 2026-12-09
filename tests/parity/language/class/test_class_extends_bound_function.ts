// `super(...)` to a bound function constructs its target
// (BoundFunctionExoticObjects.[[Construct]]): the bound arguments come first,
// the bound `this` is ignored, the target body runs on the subclass instance,
// and `new.target` stays the derived class. A bound function has no
// `prototype` of its own, so the heritage needs one assigned.
function show(label: string, f: () => unknown): void {
  try {
    console.log(label, f());
  } catch (e) {
    console.log(label, "threw", (e as Error).constructor.name);
  }
}

function F(this: any, ...args: number[]) {
  this.args = args.join();
  this.nt = new.target ? new.target.name : String(new.target);
}

const B: any = F.bind({ bound: true });
B.prototype = F.prototype;
class S extends B {
  constructor() {
    super(7);
  }
}
const s: any = new S();
show("bound function", () => [s.args, s.nt, s.bound, s instanceof S, s instanceof F].join());

const BA: any = F.bind(null, 1, 2);
BA.prototype = F.prototype;
class SA extends BA {
  constructor(...rest: number[]) {
    super(...rest);
  }
}
const sa: any = new SA(3, 4);
show("bound args first, spread", () => [sa.args, sa.nt, sa instanceof SA, sa instanceof F].join());

const BB: any = BA.bind(null, 0);
BB.prototype = F.prototype;
class SB extends BB {}
const sb: any = new SB(9);
show("nested bind, implicit constructor", () => [sb.args, sb instanceof SB, sb instanceof F].join());

class K {
  y: number;
  z: number;
  constructor(y: number, z: number) {
    this.y = y;
    this.z = z;
  }
  sum() {
    return this.y + this.z;
  }
}
const BK: any = K.bind(null, 5);
BK.prototype = K.prototype;
class SK extends BK {
  constructor() {
    super(6);
  }
}
const sk: any = new SK();
show("bound class", () => [sk.y, sk.z, sk.sum(), sk instanceof SK, sk instanceof K].join());

show("Reflect.construct", () => {
  const r: any = Reflect.construct(B, [3], S);
  return [r.args, r.nt, r instanceof S].join();
});
show("Reflect.construct with the bound function as newTarget", () => {
  const r: any = Reflect.construct(SB, [9], BB);
  return [r.args, r.nt, Object.getPrototypeOf(r) === F.prototype].join();
});
show("new bound", () => {
  const n: any = new B(8);
  return [n.args, n.nt, n instanceof F].join();
});
show("no prototype", () => {
  const NB: any = F.bind(null);
  class X extends NB {}
  return typeof X;
});
