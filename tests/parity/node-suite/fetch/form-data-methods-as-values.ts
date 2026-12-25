// The operations of FormData.prototype reached as values and on a subclass.
function outcome(run: () => unknown): string {
  try {
    return "gave " + String(run());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
}
const P = FormData.prototype as any;

class Form extends FormData {}
for (const form of [new FormData(), new Form()] as any[]) {
  P.append.call(form, "a", "1");
  form.append("a", "2");
  P.set.call(form, "b", 3);
  P.append.call(form, "c", null);
  console.log(form.get("a"), P.get.call(form, "a"), P.getAll.call(form, "a").join(), P.has.call(form, "b"), P.get.call(form, "missing"));
  console.log([...P.entries.call(form)].join("|"), [...P.keys.call(form)].join(), [...P.values.call(form)].join(), [...form].length);
  console.log(P.get.call(form, { toString() { return "b"; } }));
  P.delete.call(form, "a");
  console.log(form.has("a"), P.has.call(form, "a"));
  const seen: any[] = [];
  P.forEach.call(form, function (this: any, value: any, key: string, parent: any) { seen.push(key + "=" + value, parent === form, this.tag); }, { tag: "t" });
  console.log(seen.join());
}

const fake: any = { get() { return "user code ran"; }, append() { return "user code ran"; }, entries() { return "user code ran"; } };
console.log(outcome(() => P.get.call(fake, "a")));
console.log(outcome(() => P.append.call(fake, "a", "b")));
console.log(outcome(() => P.entries.call(fake)));
console.log(outcome(() => P.get.call(new FormData())));
console.log(outcome(() => P.append.call(new FormData(), "a")));
console.log(outcome(() => P.forEach.call(new FormData())));
console.log(outcome(() => P.forEach.call(new FormData(), 1)));

console.log(P[Symbol.iterator] === P.entries, P.keys.call(new FormData()).next().done);
console.log(["append", "delete", "get", "getAll", "has", "set", "keys", "values", "entries", "forEach"].map((n) => { const d: any = Object.getOwnPropertyDescriptor(P, n); return d.value.name + d.value.length + d.enumerable + d.writable + d.configurable; }).join(" "));
Object.defineProperty(P.get, "name", { value: "has" });
const last = new FormData();
last.append("x", "y");
console.log(P.get.call(last, "x"));

// The receiver and the arguments stay live while the name's ToString allocates.
const busy = new FormData();
busy.append("k", "v");
const key = { toString() { const junk: any[] = []; for (let i = 0; i < 20000; i++) junk.push({ i: "s" + i }); return junk.length ? "k" : ""; } };
let hits = 0;
for (let i = 0; i < 10; i++) if (P.get.call(busy, key) === "v") hits++;
P.append.call(busy, key, { toString() { const junk: any[] = []; for (let i = 0; i < 20000; i++) junk.push({ i: "s" + i }); return "w" + junk.length; } });
console.log(hits, P.getAll.call(busy, "k").join());

// ToString of a name or value refuses a Symbol.
for (const run of [
  () => FormData.prototype.get.call(new FormData(), Symbol("q") as any),
  () => FormData.prototype.delete.call(new FormData(), Symbol("q") as any),
  () => FormData.prototype.append.call(new FormData(), "a", Symbol("q") as any),
  () => FormData.prototype.get.call(new FormData(), undefined as any),
]) {
  try {
    console.log("gave", run());
  } catch (e: any) {
    console.log(e.name);
  }
}
