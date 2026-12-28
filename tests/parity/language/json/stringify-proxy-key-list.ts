// JSON.stringify's key list can be a Proxy around an array: its elements are
// read through the traps, and only the listed fields are written.
const value = { a: 1, b: 2, c: { a: 3, d: 4 } };
const attempt = (name: string, run: () => unknown) => {
  try {
    console.log(name, run());
  } catch (e: any) {
    console.log(name, `${e.name}: ${e.message}`);
  }
};
const keys = <T extends object>(list: T, handler: ProxyHandler<T> = {}) => new Proxy(list, handler) as any;
attempt("list", () => JSON.stringify(value, keys(["a", "c"])));
attempt("nested proxies", () => JSON.stringify(value, keys(keys(["a", "c", 1, new String("b")]))));
attempt("empty", () => JSON.stringify(value, keys([])));
attempt("indented", () => JSON.stringify(value, keys(["c", "a"]), 1));
attempt("array value", () => JSON.stringify([value], keys(["d", "c"])));
const read: string[] = [];
attempt("reads", () =>
  JSON.stringify(value, keys(["a", "b"], { get(target: any, key) { read.push(String(key)); return target[key]; } })));
console.log(read);
attempt("length from the trap", () =>
  JSON.stringify(value, keys(["a", "b"], { get: (target: any, key) => (key === "length" ? 1 : target[key]) })));
attempt("throwing trap", () => JSON.stringify(value, keys(["a"], { get() { throw new RangeError("trap"); } })));
attempt("not an array", () => JSON.stringify(value, keys({ 0: "a", length: 1 })));
const { proxy, revoke } = Proxy.revocable(["a"], {});
revoke();
attempt("revoked", () => JSON.stringify(value, proxy));
