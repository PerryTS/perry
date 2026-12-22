// An ordinary enumerable accessor that allocates (so a collection can move the
// object, its key list and the key strings) in every JSON.stringify mode.
let sink: any[] = [];
function churn() {
  for (let i = 0; i < 60000; i++) sink[i & 63] = { a: i, b: [i, i + 1], c: "x" + i };
}
const REPS = 24;
function make(r: number, dynKeys: boolean, asError: boolean): any {
  const o: any = asError ? new Error("E" + r) : {};
  if (dynKeys) {
    o["first" + r] = "F" + r;
    o["n" + r] = { r };
  } else {
    o.first = "F" + r;
    o.n = { r };
  }
  Object.defineProperty(o, "g", {
    enumerable: true,
    get() {
      churn();
      return { v: "g" + r };
    },
  });
  o.after = "A" + r;
  o.arr = [r, { q: "z" + r }];
  o.last = { deep: ["L" + r] };
  return o;
}
// A getter that adds 40 keys to the object being stringified (storage changes form).
function makeGrow(r: number): any {
  const o: any = { first: "F" + r, n: { r } };
  Object.defineProperty(o, "g", {
    enumerable: true,
    get() {
      churn();
      for (let i = 0; i < 40; i++) o["add" + i] = i + r;
      return { v: "g" + r };
    },
  });
  o.after = "A" + r;
  return o;
}
const rep = (k: string, v: any) => v;
const modes: [string, (o: any) => string][] = [
  ["plain", (o) => JSON.stringify(o)],
  ["keys", (o) => JSON.stringify(o, ["first", "n", "r", "g", "v", "after", "arr", "q", "last", "deep", "message"])],
  ["indent", (o) => JSON.stringify(o, null, 2)],
  ["nestindent", (o) => JSON.stringify([o], null, 1)],
  ["fn", (o) => JSON.stringify(o, rep)],
  ["fnindent", (o) => JSON.stringify(o, rep, 2)],
];
for (const asError of [false]) {
  for (const dynKeys of [false, true]) {
    for (const [name, run] of modes) {
      let digest = 0;
      let len = 0;
      let sample = "";
      for (let r = 0; r < REPS; r++) {
        const s = run(make(r, dynKeys, asError));
        len += s.length;
        for (let i = 0; i < s.length; i++) digest = (digest * 31 + s.charCodeAt(i)) | 0;
        if (r === REPS - 1) sample = s;
      }
      console.log((asError ? "error " : "object ") + (dynKeys ? "dyn " : "lit ") + name, len, digest);
      console.log(sample);
    }
  }
}

for (const [name, run] of modes) {
  let digest = 0;
  let len = 0;
  for (let r = 0; r < REPS; r++) {
    const s = run(makeGrow(r));
    len += s.length;
    for (let i = 0; i < s.length; i++) digest = (digest * 31 + s.charCodeAt(i)) | 0;
  }
  console.log("grow " + name, len, digest);
}
