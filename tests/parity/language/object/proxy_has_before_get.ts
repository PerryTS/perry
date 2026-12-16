// InstallErrorCause (ECMA-262 20.5.8.1) and ToPropertyDescriptor (6.2.6.5)
// test a key with HasProperty before they Get it: on a Proxy options or
// descriptor object both traps run, `has` first, and a key `has` denies is
// never read. Compared with Node.
const log: string[] = [];
const traced = (target: any, present: boolean) =>
  new Proxy(target, {
    has(t, k) { log.push("has " + String(k)); return present && Reflect.has(t, k); },
    get(t, k, r) { log.push("get " + String(k)); return Reflect.get(t, k, r); },
  });
const show = (label: string, f: () => unknown) => {
  log.length = 0;
  let r: unknown;
  try { r = f(); } catch (e) { r = (e as Error).constructor.name; }
  console.log(label, JSON.stringify(r), log.join(","));
};
show("cause absent", () => "cause" in new TypeError("m", traced({ cause: 1 }, false)));
show("cause present", () => new RangeError("m", traced({ cause: 2 }, true)).cause);
show("call cause", () => (Error as any)("m", traced({ cause: 3 }, true)).cause);
show("aggregate", () => new AggregateError([], "m", traced({ cause: 4 }, true)).cause);
show("defineProperty", () => Object.getOwnPropertyDescriptor(Object.defineProperty({}, "a", traced({ value: 5, writable: true }, true)), "a"));
show("defineProperty none", () => Object.getOwnPropertyDescriptor(Object.defineProperty({}, "a", traced({ value: 6 }, false)), "a"));
show("Reflect.defineProperty", () => Reflect.defineProperty({}, "a", traced({ get: 1 }, true)));
