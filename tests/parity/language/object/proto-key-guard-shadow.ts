// DECISIONS 217: only a `const` bound to the constant "__proto__" is the
// literal key. An inner `let k` that shadows an outer `const k =
// "__proto__"` is a run-time key: the write is checked and, when the key is
// "__proto__", stops the program (exit 70) before the write.
const P = { tag: "P" };
function pick(s: string) { return s; }
const k = "__proto__";
const a: any = {};
a[k] = P;
console.log("outer const", a.tag);
{
  let k = pick("__proto__");
  const o: any = {};
  console.log("inner let", k);
  o[k] = P;
  console.log("not reached", o.tag);
}
