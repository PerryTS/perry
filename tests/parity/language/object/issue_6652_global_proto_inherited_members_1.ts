// Regression tests for #6652 (pi wall #6): bare identifiers that resolve to
// Object.prototype-INHERITED members of the global object.
const o: any = { x: 1 };
console.log("call:", hasOwnProperty.call(o, "x"), hasOwnProperty.call(o, "y"));
const h: any = hasOwnProperty;
console.log("identity:", h === Object.prototype.hasOwnProperty);
console.log("extracted:", h.call({ y: 2 }, "y"), h.call({ y: 2 }, "z"));
console.log("typeof:", typeof hasOwnProperty, typeof isPrototypeOf);
console.log("toString():", String(toString()));
try {
  (hasOwnProperty as any)("x");
  console.log("bare-call: no throw");
} catch (e: any) {
  console.log("bare-call threw:", e.constructor.name + ": " + e.message);
}
console.log("isPrototypeOf:", isPrototypeOf === Object.prototype.isPrototypeOf);
function usesInherited(obj: any, key: string): boolean {
  return hasOwnProperty.call(obj, key);
}
console.log("in-function:", usesInherited({ k: 0 }, "k"), usesInherited({}, "k"));
try {
  // @ts-ignore -- deliberately unresolvable
  issue6652NeverDefined.foo;
  console.log("missing: no throw");
} catch (e: any) {
  console.log("missing threw:", e.constructor.name + ": " + e.message);
}
