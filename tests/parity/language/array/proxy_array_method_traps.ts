// Array.prototype methods with `this` a Proxy run the internal methods
// their algorithms list (ECMA-262 23.1.3) on it, each through its trap:
// HasProperty of an index before the read (`every`, `some`, `forEach`,
// `map`, `filter`, `reduce`, `indexOf`, `slice`, `flat`, `reverse`, `sort`,
// `splice`), Get and Set of an index, `length`, DeletePropertyOrThrow.
// `includes` and `at` only Get. Compared with Node.
const log: string[] = [];
const traced = (target: any[]) =>
  new Proxy(target, {
    has(t, k) { log.push("has " + String(k)); return Reflect.has(t, k); },
    get(t, k, r) { if (typeof k === "string") log.push("get " + k); return Reflect.get(t, k, r); },
    set(t, k, v, r) { log.push("set " + String(k) + "=" + String(v)); return Reflect.set(t, k, v, r); },
    deleteProperty(t, k) { log.push("delete " + String(k)); return Reflect.deleteProperty(t, k); },
  });
const show = (label: string, f: () => unknown) => {
  log.length = 0;
  const r = f();
  console.log(label, JSON.stringify(r), log.join(","));
};
const lim = 5;
show("every", () => traced([1, , 3]).every((v: number) => v < lim));
show("some", () => traced([1, 2]).some((v: number) => v > lim));
show("forEach", () => { const s: number[] = []; traced([4, , 6]).forEach((v: number) => s.push(v)); return s; });
show("map", () => traced([1, 2]).map((v: number) => v * lim));
show("filter", () => traced([1, 7, 2]).filter((v: number) => v < lim));
show("reduce", () => traced([1, 2, 3]).reduce((a: number, v: number) => a + v, 0));
show("indexOf", () => traced([1, 2, 3]).indexOf(3));
show("slice", () => traced([1, 2, 3]).slice(1));
show("flat", () => traced([[1], 2] as any).flat());
show("includes", () => traced([1, 2]).includes(2));
show("at", () => traced([1, 2]).at(-1));
show("reverse", () => traced([1, 2, 3]).reverse().length);
show("sort", () => { const t = [3, 1, 2]; traced(t).sort(); return t; });
show("fill", () => { const t = [0, 0]; traced(t).fill(lim); return t; });
show("splice", () => { const t = [1, 2, 3]; traced(t).splice(0, 1); return t; });
