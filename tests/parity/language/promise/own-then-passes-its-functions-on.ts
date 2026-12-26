// A class whose own `then` hands the functions it is given on to a promise
// settles whatever waits for it, however that promise is typed or called.
import { callbackify } from "node:util";

class Passing { p: Promise<any>; constructor(p: Promise<any>) { this.p = p; } then(res: any, rej: any) { return this.p.then(res, rej); } }
class Loose { p: any; constructor(p: any) { this.p = p; } then(res: any, rej: any) { return this.p.then(res, rej); } }
class Split { p: Promise<any>; constructor(p: Promise<any>) { this.p = p; } then(res: any, rej: any) { this.p.then(res).catch(rej); } }
class Computed { p: any; constructor(p: any) { this.p = p; } then(...f: any[]) { return this.p["th" + "en"](...f); } }
class Applied { p: Promise<any>; constructor(p: Promise<any>) { this.p = p; } then(res: any, rej: any) { Promise.prototype.then.call(this.p, res, rej); } }
class Final { p: Promise<any>; constructor(p: Promise<any>) { this.p = p; } then(res: any, rej: any) { this.p.finally(() => res("finally")).catch(() => rej("late")); } }
class Sub extends Promise<any> { then(res: any, rej: any): any { return super.then(res, rej); } }
const literal = (p: any) => ({ then(res: any, rej: any) { return p.then(res, rej); } });
const makers: [string, (p: Promise<any>) => any][] = [["typed", (p) => new Passing(p)], ["dynamic", (p) => new Loose(p)], ["split", (p) => new Split(p)], ["computed", (p) => new Computed(p)], ["applied", (p) => new Applied(p)], ["finally", (p) => new Final(p)], ["subclass", (p) => Sub.resolve(p)], ["literal", literal]];
const take = async (n: string, f: () => any) => { try { console.log(n + " | " + String(await f())); } catch (e: any) { console.log(n + " | rejects " + String(e)); } };
const passing = async () => {
  for (const [k, make] of makers) for (const [m, p] of [["resolved", () => Promise.resolve(1)], ["rejected", () => Promise.reject(2)], ["pending", () => new Promise((r) => setTimeout(r, 1, 3))]] as [string, () => Promise<any>][]) {
    await take(`${k}, ${m}, await`, () => make(p()));
    await take(`${k}, ${m}, resolve`, () => Promise.resolve(make(p())));
    await take(`${k}, ${m}, executor`, () => new Promise((r) => r(make(p()))));
    await take(`${k}, ${m}, then returns it`, () => Promise.resolve(0).then(() => make(p())));
    await take(`${k}, ${m}, all`, () => Promise.all([make(p()), 7]));
    await take(`${k}, ${m}, race`, () => Promise.race([make(p())]));
    await take(`${k}, ${m}, own call`, () => new Promise((res, rej) => { make(p()).then(res, rej); }));
  }
  await take("callbackify", () => new Promise((r) => (callbackify(() => new Passing(Promise.resolve(4)) as any) as any)((e: any, v: any) => r([e, v].join()))));
};
passing();
