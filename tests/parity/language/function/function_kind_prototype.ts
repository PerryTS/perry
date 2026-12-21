// The [[Prototype]] of an async, generator or async-generator function is the
// intrinsic one of its kind (ECMA-262 27.7.3, 27.3.3, 27.4.3), and what the
// program stores there or links instead is what the function reads.
// Negative control: PERRY_FACTS_SABOTAGE=fnkindproto claims Function.prototype.
async function a() { return 1; }
function* g() { yield 1; }
async function* ag() { yield 1; }
const arrow = async () => 1;
const method = { async m() { return 1; }, *n() { yield 1; } };
function plain() {}
const bound = a.bind(null);

// three.js isPlainObject.
function isPlainObject(o: any): boolean {
  if (o === null || typeof o !== "object") return false;
  return Object.getPrototypeOf(o) === Object.prototype;
}
console.log([a, g, {}, [], null, new Map()].map(isPlainObject).join());

const proto = (o: any) => Object.getPrototypeOf(o);
console.log(proto(a) === proto(arrow), proto(a) === proto(method.m), proto(a) === proto(bound));
console.log(proto(g) === proto(method.n), proto(g) === proto(ag), proto(a) === proto(g));
for (const f of [a, g, ag, arrow, plain] as any[]) {
  const p = proto(f);
  console.log(
    p === Function.prototype,
    proto(p) === Function.prototype || p === Function.prototype,
    p === f.__proto__,
    p[Symbol.toStringTag],
    p.constructor.name,
    p.constructor === Function,
    f.constructor === p.constructor,
    f instanceof Function,
    typeof f.call,
  );
}
console.log(proto(ag).prototype === proto(ag.prototype), proto(g).prototype === proto(g.prototype));

// A rejection handler that only runs because `AGP.next` is the real one.
let hits = 0;
function hit() { hits++; }
const AGP: any = proto(ag).prototype;
const pending = AGP.next.call(undefined).then(() => 0, () => hit());

// A store on the kind's prototype is read through every function of the kind.
proto(a).run = function () { return "run " + typeof this; };
console.log((arrow as any).run(), (a as any).run(), (g as any).run, (plain as any).run);
delete proto(a).run;
console.log((arrow as any).run);

// A relinked function has what it was given.
async function moved() {}
Object.setPrototypeOf(moved, { run() { return "given"; } });
console.log((moved as any).run(), (moved as any).call, proto(moved) === proto(a));

pending.then(() => console.log("hits", hits));
