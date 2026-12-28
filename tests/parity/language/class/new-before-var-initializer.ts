// A `var` that a class expression initializes is undefined above its declaration.
const attempt = (f: () => unknown) => {
  try {
    return f();
  } catch (e: any) {
    return e.constructor.name + ": " + e.message;
  }
};
let early: unknown;
try {
  early = new Late();
} catch (e: any) {
  early = e.constructor.name + ": " + e.message;
}
console.log(early);
const later = () => (new Late() as any).v;
console.log(attempt(later));
var Late: any = class Inner { v = 1; };
console.log(attempt(later), new Late() instanceof Late, Late.name);
