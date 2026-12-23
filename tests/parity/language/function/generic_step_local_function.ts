// A function local to a generic generator, async function or async generator, made before a suspension and
// called after it: called directly, passed on, stored in an object, returned, calling itself.
class Box { v: any = 1; w: any = 1; get() { return this.v; } }
const bx = new Box();
const show = (label: string, r: any) => { console.log(label, String(r), bx.get() + 1, bx.w + 1); bx.v = 1; bx.w = 1; };

function* gen<T>(xs: T[]): Generator<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { yield 0; f(x); }
  yield acc + 1;
}
function* genSelf<T>(xs: T[]): Generator<any> {
  let acc: any = 0;
  const f = (k: T, d: number = 2): void => { if (d > 0) { f(k, d - 1); return; } acc = k; bx.v = "t" + acc; };
  for (const x of xs) { f(x); }
  yield 0;
  yield acc + 1;
}
function* genCatch<T>(xs: T[]): Generator<any> {
  let acc: any = 0;
  for (const x of xs) {
    try { yield 0; throw x; } catch (e) { const f = (): void => { acc = e; bx.v = "t" + acc; }; yield 0; f(); }
  }
  yield acc + 1;
}
async function direct<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; f(x); }
  return acc + 1;
}
async function passed<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; [x].forEach(f); }
  return acc + 1;
}
async function stored<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; const o = { f }; o.f(x); }
  return acc + 1;
}
async function returned<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; bx.w = x; }
  return f;
}
async function self<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (k: T, d: number = 2): void => { if (d > 0) { f(k, d - 1); return; } acc = k; bx.v = "t" + acc; };
  for (const x of xs) { await null; f(x); }
  return acc + 1;
}
async function declared<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  function f(x: T): void { acc = x; bx.v = "t" + acc; }
  for (const x of xs) { await null; f(x); }
  return acc + 1;
}
async function method<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  class L { put(x: T): void { acc = x; bx.v = "t" + acc; } }
  const l = new L();
  for (const x of xs) { await null; l.put(x); }
  return acc + 1;
}
async function inner<T>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = async (x: T): Promise<void> => { await null; acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await f(x); }
  return acc + 1;
}
async function defaulted<T = string>(xs: T[]): Promise<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; f(x); }
  return acc + 1;
}
async function outer<U>(ys: U[]): Promise<any> { const g = (v: any): any => v + "!"; await null; return g(await direct<U>(ys)); }
async function* agen<T>(xs: T[]): AsyncGenerator<any> {
  let acc: any = 0;
  const f = (x: T): void => { acc = x; bx.v = "t" + acc; };
  for (const x of xs) { await null; yield 0; f(x); }
  yield acc + 1;
}
async function* agenSelf<T>(xs: T[]): AsyncGenerator<any> {
  let acc: any = 0;
  await null; yield 0;
  const f = (k: T, d: number = 2): void => { if (d > 0) { f(k, d - 1); return; } acc = k; bx.v = "t" + acc; };
  for (const x of xs) { f(x); }
  yield acc + 1;
}
const last = (it: Iterable<any>): any => { const all = [...it]; return all[all.length - 1]; };
const lastAsync = async (it: AsyncIterable<any>): Promise<any> => { let r: any; for await (const v of it) r = v; return r; };

async function main() {
  show("gen", last(gen<string>(["a", "b"])));
  show("gen number", last(gen<number>([4, 5])));
  show("gen self", last(genSelf<string>(["a", "b"])));
  show("gen catch", last(genCatch<string>(["a", "b"])));
  show("direct", await direct<string>(["a", "b"]));
  show("direct number", await direct<number>([4, 5]));
  show("passed", await passed<string>(["a", "b"]));
  show("stored", await stored<string>(["a", "b"]));
  const r = await returned<string>(["a", "b"]); r("z"); show("returned", typeof r);
  show("self", await self<string>(["a", "b"]));
  show("declared", await declared<string>(["a", "b"]));
  show("method", await method<string>(["a", "b"]));
  show("inner", await inner<string>(["a", "b"]));
  show("defaulted", await defaulted(["a", "b"]));
  show("outer", await outer<string>(["a", "b"]));
  show("agen", await lastAsync(agen<string>(["a", "b"])));
  show("agen self", await lastAsync(agenSelf<string>(["a", "b"])));
}
main();
