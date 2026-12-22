// GetIterator of a Proxy (ECMA-262 7.4.3 / 7.4.2) calls the @@iterator method the
// get trap gives and reads `next` off its result, never off the Proxy: a trap that
// answers every other key positionally (`params[index++]`) is asked for
// @@iterator only.
class N { tag(): string { return "N"; } }
const seen: string[] = [];
function proxyParams(params: any[], positional: boolean): any {
  let index = 0;
  return new Proxy(params, {
    get: (target: any, property: any, receiver: any): any => {
      seen.push(String(property));
      if (Symbol.iterator === property) return function* () { for (const p of params) yield p; };
      if (positional && params[property] === undefined) return params[index++];
      return Reflect.get(target, property, receiver);
    },
  });
}
const f = ([a, b]: any): any => a.tag() + String(b(2));
console.log(f(proxyParams([new N(), Math.abs], true)), seen.join(","));
seen.length = 0;
console.log(f(proxyParams([new N(), Number], true)), seen.join(","));
seen.length = 0;
console.log(f(proxyParams([new N(), Math.abs], false)), seen.join(","));
seen.length = 0;
console.log(f([new N(), Math.abs]), seen.length);
const g = (...xs: any[]): string => xs.map((x: any) => typeof x).join(",");
seen.length = 0;
console.log(g(...proxyParams([1, "s"], true)), seen.join(","));
seen.length = 0;
const out: string[] = [];
for (const x of proxyParams([new N(), new N()], true)) out.push(x.tag());
console.log(out.join(""), seen.join(","));
// No callable @@iterator: TypeError, the `next` the trap would give is never read.
const bad = new Proxy({}, {
  get: (t: any, k: any): any => { seen.push(String(k)); return k === Symbol.iterator ? undefined : () => ({ done: true }); },
});
seen.length = 0;
try { const [z] = bad as any; console.log("no throw", z); } catch (e) { console.log(e instanceof TypeError, seen.join(",")); }
