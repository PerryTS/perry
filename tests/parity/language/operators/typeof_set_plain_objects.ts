// R-TYPEOF-SET: `typeof x === "number" | "object" | "function"` of a local
// whose objects are plain program objects is a tag test. Every primitive
// kind beside plain objects, and locals the rule refuses (functions, class
// instances, typed arrays, symbols), must answer as the classifier does.

function kinds(v: any): string {
  let out = "";
  out += typeof v === "number" ? "N" : "n";
  out += typeof v !== "number" ? "x" : "X";
  out += typeof v === "object" ? "O" : "o";
  out += typeof v !== "object" ? "y" : "Y";
  out += typeof v === "function" ? "F" : "f";
  out += typeof v == "number" ? "1" : "0";
  return out;
}

// Plain objects with every primitive but strings, symbols and BigInts.
function plain(i: number): any {
  let v: any;
  switch (i % 9) {
    case 0: v = 1.5; break;
    case 1: v = -0; break;
    case 2: v = NaN; break;
    case 3: v = undefined; break;
    case 4: v = null; break;
    case 5: v = true; break;
    case 6: v = [1, 2, [3]]; break;
    case 7: v = { a: 1 }; break;
    default: v = Object.create(null); break;
  }
  let r = "";
  r += typeof v === "number" ? "N" : "n";
  r += typeof v === "object" ? "O" : "o";
  r += typeof v === "function" ? "F" : "f";
  r += typeof v !== "number" ? "x" : "X";
  r += typeof v !== "object" ? "y" : "Y";
  return r;
}

// Plain objects beside strings and BigInts: the number test keeps the
// string and BigInt tags, the object test is not taken by the rule.
function mixed(i: number): string {
  let v: any;
  switch (i % 6) {
    case 0: v = "s"; break;
    case 1: v = "a longer string than five"; break;
    case 2: v = 10n; break;
    case 3: v = [i]; break;
    case 4: v = 2 ** 31; break;
    default: v = false; break;
  }
  let r = "";
  r += typeof v === "number" ? "N" : "n";
  r += typeof v === "object" ? "O" : "o";
  r += typeof v === "function" ? "F" : "f";
  return r;
}

// Refused: a function, a class instance, a typed array, a symbol.
class K { x = 1; }
function refused(i: number): string {
  let v: any;
  switch (i % 5) {
    case 0: v = function () {}; break;
    case 1: v = new K(); break;
    case 2: v = new Uint8Array(4); break;
    case 3: v = Symbol("s"); break;
    default: v = [i]; break;
  }
  let r = "";
  r += typeof v === "number" ? "N" : "n";
  r += typeof v === "object" ? "O" : "o";
  r += typeof v === "function" ? "F" : "f";
  return r;
}

let a = "", b = "", c = "";
for (let i = 0; i < 18; i++) a += plain(i) + " ";
for (let i = 0; i < 12; i++) b += mixed(i) + " ";
for (let i = 0; i < 10; i++) c += refused(i) + " ";
console.log(a);
console.log(b);
console.log(c);
console.log(kinds(1), kinds("s"), kinds(null), kinds([]), kinds(() => 1));
// An int-tagged Number and a large double in the same plain local.
let w: any = [0];
let s = 0;
for (let i = 0; i < 100; i++) {
  w = i % 3 === 0 ? i : i % 3 === 1 ? i * 0.5 : [i];
  if (typeof w === "number") s += w;
  else if (typeof w === "object") s += w[0] * 1000;
}
console.log(s);
