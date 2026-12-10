// The step closure of an async body that awaits is a body the transform
// derived; it has no [[Construct]] and is born with the own slots its info
// names (BIRTHSLOT). Nested async functions, methods, arrows and async
// generators that capture and await all run.
function outer(a: number, b: number) {
  async function af(x: number): Promise<number> { await null; return x + b; }
  const ar = async (x: number): Promise<number> => { await x; return a; };
  const o = { async am(): Promise<number> { await 0; return a * 10; } };
  class C { async m(): Promise<number> { await 0; return b * 10; } }
  const ag = async function* (k: number): AsyncGenerator<number> { yield await af(k); };
  return { af, ar, o, c: new C(), ag };
}
const r = outer(1, 2);
console.log(Object.prototype.hasOwnProperty.call(r.af, "prototype"), Object.prototype.hasOwnProperty.call(r.ar, "prototype"));
r.af(5)
  .then((v) => console.log("af", v))
  .then(() => r.ar(9))
  .then((v) => console.log("ar", v))
  .then(() => r.o.am())
  .then((v) => console.log("am", v))
  .then(() => r.c.m())
  .then((v) => console.log("m", v))
  .then(() => r.ag(3).next())
  .then((s) => console.log("ag", s.value, s.done));
