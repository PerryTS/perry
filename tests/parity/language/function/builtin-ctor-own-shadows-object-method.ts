// An own property stored on a constructor shadows the Object.prototype method
// of the same name, on built-in constructors and on functions alike.
function mine(k: any) { return "mine " + k; }
(Error as any).hasOwnProperty = function (k: any) { return "error " + k; };
console.log((Error as any).hasOwnProperty("x"));
const RE: any = RangeError;
RE.hasOwnProperty = mine;
console.log(RE.hasOwnProperty("y"));
(Array as any).hasOwnProperty = mine;
console.log((Array as any).hasOwnProperty("z"));
function F(this: any) {}
(F as any).hasOwnProperty = (k: any) => "f " + k;
console.log((F as any).hasOwnProperty("x"));
// Receivers without the own property keep the built-in.
const o: any = { a: 1 };
console.log(o.hasOwnProperty("a"), o.hasOwnProperty("b"));
console.log((Map as any).hasOwnProperty("prototype"), (Map as any).hasOwnProperty("nope"));
