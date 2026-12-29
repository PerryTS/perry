// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: this case writes "__proto__" through a computed or copied key,
// which stops a default build (exit 70); the flag gives the Node treatment tested here.
// Object spread and object rest copy with CopyDataProperties (ECMA-262 7.3.25):
// CreateDataPropertyOrThrow defines each key, so a source own key "__proto__"
// becomes an own data property and the copy keeps %Object.prototype%.
// Object.assign (20.1.2.1) writes with Set: the same key runs the
// %Object.prototype% __proto__ setter and changes the target's prototype.
const p: any = { marker: "p" };
const src: any = { ["__proto__"]: p, a: 1 };
console.log(Object.getPrototypeOf(src) === Object.prototype, Object.keys(src).join(","));

const spread: any = { ...src };
console.log(
  "spread",
  Object.getPrototypeOf(spread) === Object.prototype,
  Object.prototype.hasOwnProperty.call(spread, "__proto__"),
  Object.keys(spread).join(","),
  spread.marker === undefined,
);

const { a, ...rest }: any = src;
console.log(
  "rest",
  a,
  Object.getPrototypeOf(rest) === Object.prototype,
  Object.prototype.hasOwnProperty.call(rest, "__proto__"),
  Object.keys(rest).join(","),
  rest.marker === undefined,
);

const assigned: any = Object.assign({}, src);
console.log(
  "assign",
  Object.getPrototypeOf(assigned) === p,
  Object.prototype.hasOwnProperty.call(assigned, "__proto__"),
  Object.keys(assigned).join(","),
  assigned.marker,
);
