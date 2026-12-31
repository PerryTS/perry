// Reads of a key that the prototype chain never has, or has as one number, on
// classes and constructor functions whose prototype the program writes to.
// The compiler may put the value in place of such a read. Next to them, reads
// that look the same and have no one value: each class here is read through
// `any` in a loop, and each has one reason that forbids the constant.
const show = (...v: any[]) => console.log(...v.map((x) => (Object.is(x, -0) ? "-0" : String(x))));

// One value: the constant, and `undefined` for a key nobody stores.
class Plain { a: number; constructor(v: number) { this.a = v; } m() { return 1; } }
(Plain.prototype as any).plainKey = 26;
function Func(this: any, v: number) { this.a = v; }
(Func as any).prototype.m = function () { return 1; };
(Func as any).prototype.funcKey = 9007199254740991;
const plain: any[] = [new Plain(1), new Plain(2)];
const func: any[] = [new (Func as any)(1), new (Func as any)(2)];
let sum = 0;
for (let i = 0; i < 8; i++) {
  const p = plain[i & 1], f = func[i & 1];
  sum += p.plainKey + (p.nobody === undefined ? 1 : 2) + (f.nobody ? 4 : 8);
  if (i > 5) show(p.plainKey, p.nobody, f.funcKey, f.funcKey + 1, f.nobody, p.plainKey % 5);
}
show("sum", sum);

// The receiver may be undefined: the read throws, the constant does not hide it.
for (let i = 1; i < 4; i++) {
  const p = plain[i], f = func[i];
  try { show(p.nobody); } catch (e: any) { show(e.name, e.message); }
  try { show(p.plainKey + 1); } catch (e: any) { show(e.name, e.message); }
  try { p.plainKey; show("no throw"); } catch (e: any) { show(e.name); }
  try { show(f.funcKey); } catch (e: any) { show(e.name, e.message); }
}

// The store comes after the first read.
class Late { a = 1; }
const late: any[] = [new Late(), new Late()];
const readLate = () => { for (let i = 0; i < 2; i++) { const o = late[i]; show("late", o.lateKey); } };
readLate();
(Late.prototype as any).lateKey = 26;
readLate();

// The store may not run.
class Maybe { a = 1; }
if (process.argv.length > 40) (Maybe.prototype as any).maybeKey = 26;
const maybe: any[] = [new Maybe(), new Maybe()];
for (let i = 0; i < 2; i++) { const o = maybe[i]; show("maybe", o.maybeKey); }

// A second value, from a callback and through another name of the prototype.
class Twice { a = 1; }
(Twice.prototype as any).twiceKey = 26;
const twice: any[] = [new Twice(), new Twice()];
const readTwice = () => { for (let i = 0; i < 2; i++) { const o = twice[i]; show("twice", o.twiceKey, o.twiceKey + 1); } };
readTwice();
[27, 28].forEach((v) => { (Twice.prototype as any).twiceKey = v; readTwice(); });
const alias: any = { p: Twice.prototype };
alias.p.twiceKey = 29;
readTwice();

// Two prototypes with two values, and one that lacks the key.
class One { a = 1; }
class Two { b = 1; }
class None { c = 1; }
(One.prototype as any).pairKey = 26;
(Two.prototype as any).pairKey = 27;
const pair: any[] = [new One(), new Two(), new None()];
for (let i = 0; i < 6; i++) { const o = pair[i % 3]; show("pair", o.pairKey); }

// Primitives and other objects beside the instance.
class Mixed { a = 1; }
(Mixed.prototype as any).mixedKey = 26;
const mixed: any[] = [new Mixed(), "text", 5, true, Symbol.iterator];
for (let i = 0; i < 5; i++) { const o = mixed[i]; show("mixed", o.mixedKey); }

// Values that are no integer Number.
class Other { a = 1; }
(Other.prototype as any).zeroKey = -0;
(Other.prototype as any).halfKey = 0.5;
(Other.prototype as any).nanKey = NaN;
(Other.prototype as any).textKey = "s";
const other: any[] = [new Other(), new Other()];
for (let i = 0; i < 2; i++) { const o = other[i]; show("other", o.zeroKey, 1 / o.zeroKey, o.halfKey, o.nanKey, o.textKey); }

// An own key hides the prototype's, a subclass prototype too.
class Base { a = 1; }
class Sub extends Base { z = 1; }
(Base.prototype as any).ownKey = 26;
(Base.prototype as any).subKey = 26;
(Sub.prototype as any).subKey = 30;
const own: any[] = [new Base(), new Sub()];
const readOwn = () => { for (let i = 0; i < 2; i++) { const o = own[i]; show("own", o.ownKey, o.subKey); } };
readOwn();
own[1].ownKey = 5;
readOwn();
delete own[1].ownKey;
readOwn();
