// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: "__proto__" through a key the compiler cannot see stops a
// default build (exit 70); the flag gives the Node treatment tested here.
function put(t: any, key: string, v: any): void { t[key] = v; }
const p: any = { tag: "P" };
const names = ["x", "__proto__"];
const out: string[] = [];
for (const name of names) {
  const t: any = new Uint8Array(2);
  put(t, name, p);
  out.push(name + ":" + (Object.getPrototypeOf(t) === p) + ":" + t.tag);
}
console.log(out.join(" "));
