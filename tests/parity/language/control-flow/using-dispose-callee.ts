// `using` / `await using` call the resource's dispose method at every exit
// of the scope, with `this` = the resource: a method, an arrow, a class
// method, a getter's function, on a normal and on a throw completion.
const D = (Symbol as any).dispose;
const AD = (Symbol as any).asyncDispose;
const log: any[] = [];

const viaMethod = (id: number): any => ({ id, [D]() { log.push(["method", this.id]); } });
const viaArrow = (id: number): any => ({ id, [D]: () => { log.push(["arrow", id]); } });
const viaGetter = (id: number): any => ({
  id,
  get [D]() { return function (this: any) { log.push(["got", this.id]); }; },
});
class Res {
  id: number;
  constructor(id: number) { this.id = id; }
  [Symbol.dispose]() { log.push(["class", this.id]); }
}
class ARes {
  id: number;
  constructor(id: number) { this.id = id; }
  async [Symbol.asyncDispose]() { await null; log.push(["aclass", this.id]); }
}
const viaAsync = (id: number): any => ({ id, async [AD]() { await null; log.push(["async", this.id]); } });
const viaAsyncArrow = (id: number): any => ({ id, [AD]: async () => { log.push(["aarrow", id]); } });
const viaSyncInAsync = (id: number): any => ({ id, [D]() { log.push(["sync-in-await", this.id]); } });
const throwing = (id: number): any => ({ id, [D]() { log.push(["throwing", this.id]); throw new Error("d" + id); } });

function plain(): void {
  using a = viaMethod(1);
  using b = viaArrow(2);
  using c = viaGetter(3);
  using d = new Res(4);
  using e = null as any;
  using f = undefined as any;
  log.push(["body", a.id + b.id + c.id + d.id, e, f]);
}
function bodyThrows(): void {
  using a = viaMethod(5);
  using b = viaArrow(6);
  throw new Error("body");
}
function disposerThrows(): number {
  using a = throwing(7);
  using b = viaMethod(8);
  return 1;
}
async function asyncPlain(): Promise<void> {
  await using a = viaAsync(9);
  await using b = viaAsyncArrow(10);
  await using c = new ARes(11);
  await using d = viaSyncInAsync(12);
  await using e = null as any;
  log.push(["abody", a.id + b.id + c.id + d.id, e]);
}
async function asyncThrows(): Promise<void> {
  await using a = viaAsync(13);
  await using b = viaMethod(14);
  throw new Error("abody");
}
async function asyncDisposerThrows(): Promise<void> {
  await using a = { [AD]: async () => { log.push(["arej", 15]); throw new Error("ad15"); } } as any;
  log.push(["abody2"]);
}

plain();
try { bodyThrows(); } catch (e: any) { log.push(["caught", e.message]); }
try { disposerThrows(); } catch (e: any) { log.push(["caught", e.message]); }
(async () => {
  await asyncPlain();
  try { await asyncThrows(); } catch (e: any) { log.push(["acaught", e.message]); }
  try { await asyncDisposerThrows(); } catch (e: any) { log.push(["acaught", e.message]); }
  for (const x of log) console.log(JSON.stringify(x));
})();
