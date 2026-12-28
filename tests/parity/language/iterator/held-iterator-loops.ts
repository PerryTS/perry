// A method that returns a built-in iterator which the program holds too: the
// loop and the program step the same object.
const m = new Map<any, any>([["a", 1], ["b", 2], ["c", 3], ["d", 4], ["e", 5]]);
const s = new Set<any>(["v", "w", "x", "y"]);
const a = ["p", "q", "r", "s"];
const box = (src: any, held: any[] = []): any => ({
  held,
  keys() { const it = src.keys(); held.push(it); return it; },
  values() { const it = src.values(); held.push(it); return it; },
  entries() { const it = src.entries(); held.push(it); return it; },
});
function skipping(b: any): string {
  let out = "";
  for (const k of b.keys()) out += `${k}>${b.held[0].next().value} `;
  for (const v of b.values()) out += `${v}>${b.held[1].next().value} `;
  for (const [k, v] of b.entries()) out += `${k}${v}>${b.held[2].next().value} `;
  for (const e of b.entries()) out += `${e}>${b.held[3].next().done} `;
  return out + b.held.map((it: any) => it.next().done).join();
}
for (const src of [m, s, a]) console.log(skipping(box(src)));

function leaving(b: any): string {
  let out = "";
  for (const k of b.keys()) { out += k; break; }
  for (const [k, v] of b.entries()) { out += k + v; break; }
  return `${out} ${[...b.held[0]]} ${[...b.held[1]]} ${JSON.stringify(b.held[0].next())}`;
}
for (const src of [m, s, a]) console.log(leaving(box(src)));

// Started, ended and shared by two loops.
const again = { keys: (it => () => it)(m.keys()) };
again.keys().next();
let shared = "";
for (const k of (again as any).keys()) { shared += k; for (const j of (again as any).keys()) { shared += j + "."; break; } }
for (const k of (again as any).keys()) shared += "never" + k;
console.log(shared);

// The collection changes, and the iterator gets members of its own.
function changing(b: any, src: any): string {
  let out = "";
  for (const k of b.keys()) {
    out += k;
    if (k === "a" || k === "v") { src.delete("b"); src.delete("w"); src instanceof Map ? src.set("z", 9) : src.add("z"); }
    if (k === "c" || k === "x") {
      const it = b.held[0];
      for (let i = 0; i < 20; i++) it["own" + i] = i;
      it.next = () => ({ done: true, value: undefined });
      it.return = () => { out += "closed"; return {}; };
    }
    if (k === "e" || k === "y") { src.clear(); src instanceof Map ? src.set("last", 1) : src.add("last"); }
  }
  return out;
}
for (const make of [() => new Map(m), () => new Set(s)]) { const src = make(); console.log(changing(box(src), src)); }

function closing(b: any): string {
  let out = "";
  for (const k of b.keys()) { b.held[0].return = () => { out += "closed"; return {}; }; out += k; break; }
  return out;
}
console.log(closing(box(m)), closing(box(a)));

// An iterator of another view than the method's name, and no iterator.
const odd: any = { keys: () => m.entries(), values: () => ["one", "two"], entries: () => new Map([["i", 1]]).keys() };
let mixed = "";
for (const k of odd.keys()) mixed += k + ";";
for (const v of odd.values()) mixed += v + ";";
try { for (const [k] of odd.entries()) mixed += k + ";"; } catch (e) { mixed += "!"; }
console.log(mixed);

function arrays(): string {
  let out = "";
  const grown = [1, 2];
  const b = box(grown);
  for (const v of b.values()) { out += v; if (grown.length < 4) grown.push(v + 5); }
  for (const i of b.keys()) { out += "k" + i; if (i === 1) grown.length = 2; }
  const bytes = box(new Uint8Array([7, 8]));
  for (const v of bytes.values()) out += "b" + v;
  for (const [i, v] of box([, "hole"]).entries()) out += `${i}:${v},`;
  return out;
}
console.log(arrays());

const many = new Map<string, any>();
for (let i = 0; i < 300; i++) many.set("key" + i, { v: "v" + i });
let size = 0;
for (const [k, o] of box(many).entries()) {
  const garbage = Array.from({ length: 20 }, (_, i) => ({ i, k: "g" + i }));
  size += garbage.length + k.length + o.v.length;
}
for (const e of box(many).entries()) size += [e, { e }].length + e[0].length + e[1].v.length;
console.log(size);
