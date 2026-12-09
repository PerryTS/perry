// A builtin keeps its state in internal slots (ECMA-262 27.3.3 DisposableStack
// [[DisposeCapability]] / [[DisposableState]], 27.1.2.1 iterator helper
// [[UnderlyingIterator]] and generator state): a program property added to
// the object is an ordinary own property next to them and never replaces
// them, and no key, JSON or symbol listing shows them.
function show(label: string, f: () => unknown): void {
  try {
    console.log(label, JSON.stringify(f()));
  } catch (e) {
    console.log(label, "threw", (e as Error).name);
  }
}
function own(o: object): unknown {
  return [Object.keys(o), Reflect.ownKeys(o).map(String), JSON.stringify(o)];
}

const log: string[] = [];
const ds: any = new DisposableStack();
show("ds fresh", () => own(ds));
ds.x = 1;
ds.use({ [Symbol.dispose]() { log.push("use"); } });
ds.y = "two";
ds.adopt(7, (v: number) => log.push("adopt " + v));
ds.defer(() => log.push("defer"));
for (let i = 0; i < 20; i++) ds["k" + i] = i;
show("ds own", () => own(ds).slice(0, 2).map((l: any) => l.slice(0, 4)));
show("ds json", () => JSON.stringify(ds).slice(0, 30));
show("ds disposed before", () => ds.disposed);
ds.dispose();
show("ds log", () => log);
show("ds disposed after", () => ds.disposed);
show("ds props", () => [ds.x, ds.y, ds.k19]);
show("ds use after dispose", () => ds.defer(() => {}));

const ds2: any = new DisposableStack();
ds2.a = 1;
ds2.defer(() => log.push("moved"));
ds2.b = 2;
const ds3: any = ds2.move();
show("ds2 after move", () => [ds2.disposed, ds2.a, ds2.b, Object.keys(ds2)]);
show("ds3 fresh keys", () => own(ds3));
ds3.c = 3;
ds3.dispose();
show("ds3 log", () => [log[log.length - 1], ds3.disposed, Object.keys(ds3)]);

const ads: any = new AsyncDisposableStack();
ads.x = 1;
ads.defer(async () => { log.push("async defer"); });
ads.z = 2;
show("ads own", () => own(ads));

function* gen() { yield 1; yield 2; yield 3; yield 4; }
const m: any = gen().map((v: number) => v * 10);
show("map fresh", () => own(m));
m.x = 1;
show("map first", () => m.next());
m.y = 2;
show("map rest", () => [...m]);
show("map own", () => own(m));
const f: any = gen().filter((v: number) => v % 2 === 0);
f.x = 1; f.y = 2; f.z = 3;
show("filter", () => [...f]);
const t: any = gen().take(2);
t.x = 1;
show("take", () => [...t, Object.keys(t)]);
const d: any = gen().drop(1);
d.x = 1;
show("drop", () => [...d]);
const fm: any = gen().flatMap((v: number) => [v, -v]);
fm.x = 1;
show("flatMap", () => [...fm]);
const chained: any = gen().map((v: number) => v + 1).filter((v: number) => v > 2).take(5);
chained.x = 1;
show("chained", () => [...chained]);
const w: any = Iterator.from({ next() { return { done: false, value: 5 }; } } as any);
w.x = 1;
show("from wrapper", () => [w.next().value, own(w)]);
const ret: any = gen().map((v: number) => v);
ret.x = 1;
show("helper return", () => [ret.return(), ret.next()]);

await ads.disposeAsync();
show("ads log", () => [log[log.length - 1], ads.disposed, ads.x, ads.z]);
