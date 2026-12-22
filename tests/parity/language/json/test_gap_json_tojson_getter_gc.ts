// JSON.stringify of a value whose `toJSON` is a getter that allocates enough
// to collect (and, with a moving collector, to move the value) and then
// returns undefined: the value is serialized as an ordinary object/array, read
// at its address after the getter. Errors, plain objects and arrays; compact,
// indent, function replacer and key list; as the root and as a member followed
// by a sibling.
let sink: any[] = [];
function churn() {
  for (let i = 0; i < 60000; i++) sink[i & 63] = { a: i, b: [i, i + 1], c: "x" + i };
}
function make(kind: string, r: number): any {
  let v: any;
  if (kind === "array") {
    v = [r, { s: "v" + r }];
  } else {
    v = kind === "error" ? new Error("m" + r) : {};
    v.code = "C" + r;
    v.info = { r, s: "v" + r };
  }
  Object.defineProperty(v, "toJSON", {
    enumerable: false,
    configurable: true,
    get() {
      churn();
      return undefined;
    },
  });
  return v;
}
// Optional "kind:mode:at" argument runs one case (for a crash table).
const only = process.argv[2];
const keys = ["x", "y", "n", "t", "code", "info", "r", "s"];
function run(mode: string, root: any): string | undefined {
  if (mode === "none") return JSON.stringify(root);
  if (mode === "indent") return JSON.stringify(root, null, 2);
  if (mode === "function") return JSON.stringify(root, (k: string, v: any) => v);
  return JSON.stringify(root, keys);
}
for (const kind of ["error", "object", "array"]) {
  for (const mode of ["none", "indent", "function", "keys"]) {
    for (const at of ["root", "nested"]) {
      if (only && only !== `${kind}:${mode}:${at}`) continue;
      for (let r = 0; r < 6; r++) {
        const v = make(kind, r);
        const root = at === "root" ? v : { x: v, y: { n: r, t: "w" + r } };
        const out = run(mode, root);
        console.log(kind, mode, at, r, String(out).replace(/\n\s*/g, " "));
      }
    }
  }
}
console.log("done");
