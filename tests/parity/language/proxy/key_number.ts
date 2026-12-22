// A Proxy trap gets the property key P itself (ECMA-262 10.5.5-10.5.10), and
// ToPropertyKey of a Number is its ToString (7.1.19, 6.1.6.1.20): `px[0]` passes
// the String "0", never a Number, a Symbol or a member name.
const seen: string[] = [];
const note = (trap: string, k: any): void => { seen.push(trap + ":" + typeof k + ":" + String(k)); };
function watch(target: any): any {
  return new Proxy(target, {
    get: (t: any, k: any, r: any): any => { note("get", k); return Reflect.get(t, k, r); },
    set: (t: any, k: any, v: any, r: any): boolean => { note("set", k); return Reflect.set(t, k, v, r); },
    has: (t: any, k: any): boolean => { note("has", k); return Reflect.has(t, k); },
    deleteProperty: (t: any, k: any): boolean => { note("delete", k); return Reflect.deleteProperty(t, k); },
    getOwnPropertyDescriptor: (t: any, k: any): any => { note("gopd", k); return Reflect.getOwnPropertyDescriptor(t, k); },
    defineProperty: (t: any, k: any, d: any): boolean => { note("define", k); return Reflect.defineProperty(t, k, d); },
  });
}
const flush = (label: string, ...vals: any[]): void => { console.log(label, vals.map((v: any) => String(v)).join("|"), seen.join(",")); seen.length = 0; };
const px = watch([10, 20, 30]);
const idx: number[] = [0, 2, 1.5, -1, NaN, 1 / 0, -1 / 0, 1e21, 1e-7, -0];
flush("get", ...idx.map((i: number) => px[i]));
flush("has", ...idx.map((i: number) => i in px));
px[idx[1]] = 31; px[idx[2]] = 15;
flush("set", px[2], px[1.5]);
flush("gopd", Object.getOwnPropertyDescriptor(px, idx[0] as any)!.value, Object.getOwnPropertyDescriptor(px, idx[3] as any));
Object.defineProperty(px, idx[0] as any, { value: 11, writable: true, enumerable: true, configurable: true });
flush("define", px[0]);
flush("delete", delete px[idx[2]], delete px[idx[4]], 1.5 in px);
// Per value of a computed key: a String and a Symbol are themselves, a Number its text,
// undefined / null / a Boolean / a BigInt their ToString, an object its ToPrimitive.
const keys: any[] = ["join", Symbol.iterator, 1, undefined, null, true, 2n, { toString(): string { return "length"; } }];
flush("keys", ...keys.map((k: any) => typeof px[k]));
// The trap can tell a Number key from a name: the positional trap of a parameter list.
class N { tag(): string { return "N"; } }
function params(list: any[]): any {
  let next = 0;
  return new Proxy(list, {
    get: (t: any, k: any, r: any): any => {
      if (k === "length") return list.length;
      if (Symbol.iterator === k) return function* () { for (const p of list) yield p; };
      if (list[k] === undefined) return list[next++];
      return Reflect.get(t, k, r);
    },
  });
}
const first = ([a, b = "d"]: any): string => typeof a + "," + typeof b;
const at = (q: any, i: number): string => typeof q[i];
console.log(first(params([new N()])), at(params([new N()]), 0), at(params([new N()]), 5), typeof params([new N()]).join);
// An array-like native on the Proxy passes integer indices as Strings.
const pushed = watch([1, 2]);
Array.prototype.push.call(pushed, 7);
flush("push", pushed[2]);
flush("includes", Array.prototype.includes.call(watch([1, 2]), 2));
