// @ts-nocheck
// A shadowed `Object` (parameter, block const) whose members count reads.
let n = 0;
const fake = { get prototype() { n++; return { hasOwnProperty: O.prototype.hasOwnProperty }; } };
const O = globalThis.Object;
function f(Object, o, k) { return Object.prototype.hasOwnProperty.call(o, k); }
const o = { a: 1 };
console.log(f(fake, o, "a"), f(fake, o, "b"), n);
{
  const Object = fake;
  let s = 0;
  for (let i = 0; i < 3; i++) if (Object.prototype.hasOwnProperty.call(o, "a")) s++;
  console.log(s, n);
}
console.log(Object.prototype.hasOwnProperty.call(o, "a"), n);
