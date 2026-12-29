// A test of a local that holds `typeof v` selects by the type `v` had then,
// also where `v` or the local is written between the two.
function parse(v: any): string {
  var t;
  if (v === null) return "null";
  t = typeof v;
  if (t === "number") {
    if (v < 0) v = -v;
    return "number " + (v + 1);
  }
  if (t === "string") {
    if (v.charCodeAt(0) === 45) v = v.slice(1);
    return "string " + v.toUpperCase();
  }
  switch (t) {
    case "boolean":
      return "boolean " + !v;
    case "function":
      return "function " + v(2);
    case "object":
      v = v.length;
    case "undefined":
      return "rest " + v;
  }
  return "other " + String(v);
}
for (const v of [null, 1, -2.5, "ab", "-cd", true, (n: number) => n * 2, [1, 2], { a: 1 }, undefined, 5n, Symbol("s")]) {
  console.log(parse(v));
}

function written(v: any, w: any): string {
  const t = typeof v;
  v = w;
  if (t === "string") return "was a string, holds " + typeof v + " " + v;
  return "no string, holds " + typeof v + " " + v;
}
console.log(written("a", 1), "|", written(1, "a"), "|", written("a", { toString: () => "o" }));

function overwritten(v: any, other: boolean): string {
  let t = typeof v;
  if (other) t = "string";
  if (t === "string") return "slice " + (v.slice ? v.slice(0, 1) : "none");
  return t;
}
console.log(overwritten("xy", false), overwritten(7, true), overwritten(7, false), overwritten([8, 9], true).length);

function previous(vs: any[]): string[] {
  const out: string[] = [];
  let t = "";
  for (const x of vs) {
    let v = x;
    if (t === "number") out.push("after a number: " + v);
    t = typeof v;
    if (t === "number") out.push("number " + v.toFixed(1));
    v = null;
  }
  return out;
}
console.log(previous([1, "a", 2, 3, {}, true]).join("; "));

function written_by_closure(v: any): string {
  const t = typeof v;
  const set = () => {
    v = [t];
  };
  set();
  return t === "number" ? "number then, now " + Array.isArray(v) : t;
}
console.log(written_by_closure(1), written_by_closure("s"));
