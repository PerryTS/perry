// ToPrimitive of an array (7.1.1): an own, a subclass and an inherited
// `toString`, `valueOf`, `join` and `Symbol.toPrimitive` count at every
// conversion, and for the elements of a join.
const ops: Record<string, (a: any) => any> = {
  String: (a) => String(a), template: (a) => `${a}`, "e+a": (a) => "" + a, "a+e": (a) => a + "",
  key: (a) => Object.keys({ [a]: 1 })[0], in: (a) => a in { own: 1, j: 1, "1,2": 1 },
  Number: (a) => Number(a), plus: (a) => +a, "a-0": (a) => a - 0, "==": (a) => [a == "own", a == "j", a == "1,2"].join("/"),
  "<": (a) => a < "k", nest: (a) => [a, 3].join("|"), nested: (a) => String([a, 3]),
  concat: (a) => "x".concat(a), parseInt: (a) => parseInt(a),
};
function show(name: string, make: () => any) {
  const out: string[] = [];
  for (const k of Object.keys(ops)) {
    let r: string;
    try { r = JSON.stringify(ops[k](make())) + ""; } catch (e: any) { r = e.name; }
    out.push(k + "=" + r);
  }
  console.log(name + ": " + out.join(" "));
}
show('plain', () => [1, 2]);
show('one', () => [7]);
show('holes', () => [1, , null, undefined, [], [2, [3]]]);
show('cycle', () => { const a: any = [1]; a.push(a, 2); return a; });
show('ownToString', () => { const a: any = [1, 2]; a.toString = () => 'own'; return a; });
show('ownToStringObj', () => { const a: any = [1, 2]; a.toString = () => ({}); a.valueOf = () => 'own'; return a; });
show('ownBothObj', () => { const a: any = [1, 2]; a.toString = () => ({}); return a; });
show('ownToStringNull', () => { const a: any = [1, 2]; a.toString = null; a.valueOf = () => 5; return a; });
show('ownValueOf', () => { const a: any = [1, 2]; a.valueOf = () => 5; return a; });
show('ownJoin', () => { const a: any = [1, 2]; a.join = () => 'j'; return a; });
show('ownJoinNull', () => { const a: any = [1, 2]; a.join = null; return a; });
show('ownToPrim', () => { const a: any = [1, 2]; a[Symbol.toPrimitive] = (h: string) => 'p:' + h; return a; });
show('ownGetter', () => { const a: any = [1, 2]; Object.defineProperty(a, 'toString', { get() { return () => 'own'; } }); return a; });
class S1 extends Array { toString() { return 'own'; } }
class S2 extends Array { join() { return 'j'; } }
class S3 extends Array { [Symbol.toPrimitive](h: string) { return 'p:' + h; } }
class S4 extends Array { valueOf() { return 5; } }
class S5 extends Array { }
class S6 extends S1 { }
show('subToString', () => S1.from([1, 2]));
show('subJoin', () => S2.from([1, 2]));
show('subToPrim', () => S3.from([1, 2]));
show('subValueOf', () => S4.from([1, 2]));
show('subPlain', () => S5.from([1, 2]));
show('subSub', () => S6.from([1, 2]));
const P1 = Object.create(Array.prototype, { toString: { value() { return 'own'; } } });
const P2 = Object.create(Array.prototype, { join: { value() { return 'j'; } } });
const P3 = { __proto__: Array.prototype, [Symbol.toPrimitive](h: string) { return 'p:' + h; } };
const sp = (a: any, p: any) => Object.setPrototypeOf(a, p);
show('protoToString', () => sp([1, 2], P1));
show('protoJoin', () => sp([1, 2], P2));
show('protoToPrim', () => sp([1, 2], P3));
show('protoNull', () => sp([1, 2], null));
show('protoObject', () => sp([1, 2], Object.prototype));
show('lazy', () => { const a = JSON.parse('[1, 2]'); a.toString = () => 'own'; return a; });
show('lazyProto', () => sp(JSON.parse('[1, 2]'), P1));
show('proxy', () => new Proxy([1, 2], {}));
class L extends Array { toString() { return 'L' + this.length + super.toString(); } }
show('super', () => L.from([1, 2]));
const lit = { __proto__: Array.prototype, toString(this: any) { return 'lit' + this.length; } };
show('literalProto', () => sp([1, 2, 3], lit));
show('throws', () => { const a: any = [1, 2]; a.toString = () => { throw new RangeError('mine'); }; return a; });

let calls = '';
const counted = () => { const a: any = [1]; a.toString = () => { calls += 's'; return {}; }; a.valueOf = () => { calls += 'v'; return {}; }; return a; };
for (const k of ['String', 'key', 'Number', 'a+e']) {
  calls = '';
  try { ops[k](counted()); } catch (e: any) { calls += ' ' + e.message; }
  console.log(k, calls);
}
const sym = Symbol('q');
const symKey: any = [1];
symKey.toString = () => sym;
console.log(({ [sym]: 4 } as any)[symKey]);
// A symbol that an object converts to has no string, unlike `String(sym)`.
const byJoin: any = [1];
byJoin.join = () => sym;
const byHint: any = [1];
byHint[Symbol.toPrimitive] = () => sym;
const plain = { toString: () => sym };
for (const v of [symKey, byJoin, byHint, plain, { [Symbol.toPrimitive]: () => sym }]) {
  try { console.log(String(v)); } catch (e: any) { console.log(e.message); }
}
console.log(String(sym), typeof byJoin.toString(), typeof (plain as any).toString());
const hinted: any = [1];
hinted[Symbol.toPrimitive] = (h: string) => (h === 'number' ? 5 : 6);
console.log(Number(hinted), +hinted, `${hinted}`, hinted + 1);
// A named property that is no conversion method leaves the element join.
const node: any = [2, 3];
node.pos = 1;
const one: any = [4];
one.end = 2;
console.log(String(node), node + '', Number(one), ({ '2,3': 'k' } as any)[node]);
Object.defineProperty(node, 0, { get() { return 'g'; } });
console.log(String(node));
one.valueOf = () => 8;
console.log(String(one), Number(one), one + '');
node.join = () => 'own';
console.log(String(node), node + '');
let deep: any = [1];
for (let i = 0; i < 1000; i++) deep = [deep];
// An added member (the prototype is written from here on) changes no answer
// of an ordinary array but the one that reads it.
(Array.prototype as any).extra = 1;
console.log(String([1, [2, , null]]), Number([4]), String(deep));
console.log(String(node), String(one), Number([6]), [7] + '');
(Array.prototype as any).valueOf = function () { return 5; };
console.log(String([1, 2]), Number([1, 2]), [1, 2] + '');
