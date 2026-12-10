// ARGRET witness (R-ARGS-REP on a typed receiver): `pair`, `one`, `none` and `cell` return their
// `arguments`, so HIR types each caller's `const a` `__perry_arguments_object` while the facts prove
// it arguments-only. Its `a.length` and `a[i]` reads (Number and value context) take the arm the
// birth word guards. Each change below keeps the birth word with a changed value (a length store,
// a mapped parameter store) or leaves it (a getter, a delete, an added index, a prototype edit);
// every read must still see the changed object.
function show(v: any): string {
  if (typeof v === "string") return JSON.stringify(v);
  if (typeof v === "function") return "fn";
  return String(v);
}
function pair(x: any, y: any) { return arguments; }
function one(x: any) { return arguments; }
function none() { return arguments; }
// A sloppy mapped parameter store before the return: the element is the parameter's cell.
function cell(x: any, y: any) { x = 9; return arguments; }

function base(i: number): string {
  const a = pair(i, "b");
  let s = 0;
  for (let j = 0; j < 3; j++) s += a[0] * 2;
  return [a.length, a[0], a[1], a[2], a[5], a[1.5], a[-1], s, a[0] - 1].map(show).join("|");
}
function extra(): string {
  const a = pair(1, 2, 3, 4);
  let s = 0;
  for (let j = 0; j < a.length; j++) s += a[j];
  return [a.length, a[2], a[3], s].map(show).join("|");
}
function short(): string {
  const a = one(7);
  const b = none();
  return [a.length, a[0], a[1], a[0] * 3, b.length, b[0]].map(show).join("|");
}
function mapped(): string {
  const a = cell(1, 2);
  return [a.length, a[0], a[1], a[0] + 1].map(show).join("|");
}
function getter(): string {
  const a = pair(1, 2);
  Object.defineProperty(a, "0", { get() { return 40; } });
  return [a[0], a[0] + 2, a[1], a.length].map(show).join("|");
}
function del(): string {
  const a = pair(1, 2);
  delete a[0];
  return [a[0], a[0] * 1, a[1], a.length].map(show).join("|");
}
function lengthStore(): string {
  const a = pair(1, 2);
  a.length = 7;
  const b = pair(3, 4);
  b.length = 1;
  return [a.length, a[0], b.length, b[1]].map(show).join("|");
}
function addIdx(): string {
  const a = pair(1, 2);
  a[5] = "five";
  return [a[5], a.length, a[0]].map(show).join("|");
}
function proto(): string {
  const a = pair(1, 2);
  Object.setPrototypeOf(a, { length: 99, 2: "P", 5: "Q" });
  return [a.length, a[0], a[2], a[5]].map(show).join("|");
}
function keys(): string {
  const a = pair("x", "y");
  const k: any = "1";
  const z: any = "0";
  return [a[k], a[z], a[Symbol.iterator] === Array.prototype[Symbol.iterator], a["length"], [...a].join("+")].map(show).join("|");
}
// SW2: a deleted or redefined `length` leaves the birth word; named slot 0 is no longer the answer.
function lengthKey(): string {
  const a = pair(1, 2);
  delete a.length;
  const b = pair(3, 4);
  Object.defineProperty(b, "length", { get() { return 11; } });
  return [a.length, b.length, a[0], b[1], b[0] * 2].map(show).join("|");
}
// SW6: an index below 0 names no element (the words before the elements are named slots).
function negative(): string {
  const a = pair(1, 2);
  return [a[-1], a[-2], a[-3], a[-3] * 2, a[-1] * 2, a[-2] * 2].map(show).join("|");
}
for (let i = 0; i < 3; i++) console.log(base(i));
console.log(extra());
console.log(short());
console.log(mapped());
console.log(getter());
console.log(del());
console.log(lengthStore());
console.log(addIdx());
console.log(proto());
console.log(keys());
console.log(lengthKey());
console.log(negative());
