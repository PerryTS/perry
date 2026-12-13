// DECISIONS 217: `let k = "__proto__"` is a binding, not the literal: the
// computed write is checked and stops the program (exit 70) before the
// write, even though nothing reassigns `k`.
const P = { tag: "P" };
let k = "__proto__";
const o: any = {};
console.log("before");
o[k] = P;
console.log("not reached", o.tag);
