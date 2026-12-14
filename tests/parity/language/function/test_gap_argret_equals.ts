// ARGRET witness: the Equal.equals shape (Effect `Equal.equals`). `equals` materializes `arguments`,
// reads `arguments.length` and two elements, and its data-last form returns an arrow that reads
// `arguments[0]` of the enclosing call. HIR types `arguments` `__perry_arguments_object`; the facts
// prove it arguments-only, so every read takes the birth-word arm. `eqLength` and `eqGetter` change
// the object first (a length store keeps the birth word, a getter leaves it).
function cmp(a: any, b: any): number { return a === b ? 1 : 0; }
function equals(): any {
  if (arguments.length === 1) {
    return (self: any) => cmp(self, arguments[0]);
  }
  return cmp(arguments[0], arguments[1]);
}
function eqLength(): any {
  arguments.length = 1;
  if (arguments.length === 1) return "one:" + arguments[0] + ":" + arguments[1];
  return cmp(arguments[0], arguments[1]);
}
function eqGetter(): any {
  Object.defineProperty(arguments, "1", { get() { return 5; } });
  return arguments.length + ":" + cmp(arguments[0], arguments[1]);
}
// A deleted `length` leaves the birth word: the arm must miss.
function eqNoLength(): any {
  delete arguments.length;
  return String(arguments.length) + ":" + cmp(arguments[0], arguments[1]);
}
const eq: any = equals;
let s = 0;
for (let i = 0; i < 1000; i++) s += eq(i, i & 1 ? i : 0);
console.log(s);
console.log(eq(3)(3), eq(3)(4), eq("x", "x"), eq(NaN, NaN), eq(), eq(undefined)(undefined));
console.log(eq({}, {}), eq(1, 2, 3), eq(null)(null));
const len: any = eqLength;
console.log(len(1, 2), len(7));
const g: any = eqGetter;
console.log(g(5, 6), g(5), g(4, 5, 6));
const nl: any = eqNoLength;
console.log(nl(1, 1), nl(2));
