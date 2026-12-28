// An index name in a pattern reads the element of an Array whose index holds
// attributes of its own (defineProperty, freeze, seal), as `o[1]` does.
const byName = ({ "1": z }: any) => z;
const byNumber = ({ 1: z }: any) => z;
const show = (name: string, o: any) => console.log(name, byName(o), byNumber(o), o[1], o["1"], o.at(1));
const past: any = [...([1] as any)];
Object.defineProperty(past, "1", { value: 5 });
show("past the store", past);
const { "1": q, ...rest } = past;
let w; ({ "1": w } = past);
const { "1": d = 7 } = past;
console.log(q, rest, w, d);
const hidden: any = [1, 2, 3];
Object.defineProperty(hidden, "1", { value: 5, enumerable: false });
show("hidden", hidden);
const readonly: any = [1, 2, 3];
Object.defineProperty(readonly, "1", { writable: false });
show("read-only", readonly);
show("frozen after", Object.freeze(readonly));
show("frozen", Object.freeze([1, 2, 3]));
show("sealed", Object.seal([1, 2, 3]));
const getter: any = [1, 2, 3];
Object.defineProperty(getter, "1", { get() { return this.length * 3; } });
show("getter", getter);
const sparse: any = [1]; sparse[70000000] = 3;
console.log((({ "70000000": z }: any) => z)(sparse));
// A reverse that stops at a read-only element leaves the element readable.
const stopped: any = [...([{ v: "a" }] as any)];
Object.defineProperty(stopped, "1", { value: { v: 3 } });
try { stopped.reverse(); } catch (e: any) { console.log(e.name); }
console.log(byName(stopped).v, stopped[1].v);
// Other receivers of an index name.
const plain: any = {}; for (let i = 0; i < 3; i++) plain[i] = i * 10;
console.log(byName(plain), byName("abc"), byName(new Uint8Array([4, 5])), byName({}), byName([]));
