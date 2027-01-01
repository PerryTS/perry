// A name that a block binds to a built-in object says nothing about another
// binding of that name: its methods are those of its own value.
const map: any = new Map([["a", "map"]]);
const form = () => {
  const made = new FormData();
  made.append("a", "form");
  return made;
};
const log = (where: string, value: any) => console.log(where, value.get("a"), value.size);

{ const s = new FormData(); s.append("a", "form"); console.log("block", s.get("a")); }
for (const s of [map]) console.log("for-of", s.get("a"), s.size);
for (let s = map, i = 0; i < 1; i++) console.log("for", s.get("a"), s.size);
for (const [s] of [[map]]) console.log("for-of array", s.get("a"), s.size);
for (const { s } of [{ s: map }]) console.log("for-of object", s.get("a"), s.size);
for (const s in { ab: 1 }) console.log("for-in", s.length, s.at(0));
for await (const s of [map]) console.log("for-await", s.get("a"), s.size);
outer: for (const s of [map]) for (const t of [s]) { console.log("label", t.get("a"), s.get("a")); continue outer; }
try { throw map; } catch (s: any) { console.log("catch", s.get("a"), s.size); }
try { throw { s: map }; } catch ({ s }: any) { console.log("catch pattern", s.get("a"), s.size); }
switch (1 as number) { case 1: const s: any = map; console.log("switch", s.get("a"), s.size); }

function nested() {
  const s = new Headers({ a: "headers" });
  const reads: (() => void)[] = [() => console.log("outer closure", s.get("a"))];
  for (const s of [map]) {
    reads.push(() => console.log("loop closure", s.get("a"), s.size));
    for (const s of [new URLSearchParams("a=query")]) console.log("inner loop", s.get("a"), s.size);
    console.log("loop", s.get("a"), s.size);
  }
  { const { s } = { s: map }; console.log("pattern", s.get("a"), s.size); }
  for (const read of reads) read();
  console.log("outer", s.get("a"));
}
nested();

class Holder {
  seen = (() => { for (const s of [map]) return s.get("a") + s.size; })();
  *each() { { const s = form(); yield s.get("a"); } for (const s of [map]) yield s.get("a"); }
  async later() { { const s = form(); await s; } for (const s of [map]) { await null; return s.get("a") + s.size; } }
}
console.log("class", new Holder().seen, [...new Holder().each()], await new Holder().later());

// The value a function returns, and a local function named as another one.
function made() { { const s = form(); s.get("a"); } const s = map; return s; }
function pick(other: boolean) { if (other) { const s = form(); return s.get("a"); } else { const s = map; return s; } }
function tagged() { return new FormData(); }
function shadowed() { const tagged = () => map; const result = tagged(); log("local function", result); }
const first = made();
console.log("returned", first.get("a"), first.size);
const second: any = pick(false);
console.log("branch", second.get("a"), second.size, tagged().get("a"));
shadowed();

// One `var` is one binding in every block that declares it.
function hoisted() { { var s: any = form(); } console.log("var", s.get("a")); var s: any = map; console.log("var again", s.get("a"), s.size); }
hoisted();
