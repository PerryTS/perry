// Object.defineProperty on objects with few and with very many keys: the value
// lands on the key that was named, whatever holds the key list.
const names = ["a", "id", "5", "-1", "4294967295", "#x", "\uD800", "é€", "a_long_property_name", "__x__"];
const show = (o: any, k: PropertyKey) => {
  const d = Object.getOwnPropertyDescriptor(o, k);
  if (!d) return "absent";
  return `${d.get ? "get=" + d.get.call(o) : "v=" + String(d.value)} w=${d.writable} e=${d.enumerable} c=${d.configurable}`;
};
const attempt = (label: string, f: () => unknown) => {
  try {
    f();
    console.log(label, "ok");
  } catch (e: any) {
    console.log(label, e.constructor.name);
  }
};

class Base {
  tag = "base";
  #x = 1;
  read() {
    return this.#x;
  }
}
class Sub extends Base {
  tag = "sub";
}

function fill(n: number, o: any = {}) {
  for (let i = 0; i < n; i++) Object.defineProperty(o, "p" + i, { value: i, enumerable: true, writable: true, configurable: true });
  return o;
}

for (const n of [0, 8, 9, 40, 64, 1000, 2000, 10000]) {
  console.log("== size", n);
  const o = fill(n);
  for (const k of names) Object.defineProperty(o, k, { value: k.length, enumerable: true, configurable: true });
  // redefinition of a non-writable, configurable key
  for (const k of names) Object.defineProperty(o, k, { value: k + "!" });
  console.log(JSON.stringify(names.map((k) => show(o, k))));
  const keys = Object.keys(o);
  console.log(keys.length, JSON.stringify([keys.slice(0, 6), keys.slice(-6)]));

  // delete, then define again: the key moves to the end
  delete o.a;
  delete o.a_long_property_name;
  Object.defineProperty(o, "a", { value: "back", enumerable: true, configurable: true });
  Object.defineProperty(o, "id", { value: "again" });
  console.log(show(o, "a"), show(o, "id"), show(o, "a_long_property_name"), JSON.stringify(Object.keys(o).slice(-3)));

  // data -> getter -> data
  let gets = 0;
  Object.defineProperty(o, "id", { get: () => "got" + ++gets, configurable: true });
  console.log(show(o, "id"));
  Object.defineProperty(o, "id", { value: "data-again" });
  console.log(show(o, "id"), Object.keys(o).length);
  if (n > 0) {
    const mid = "p" + (n >> 1);
    Object.defineProperty(o, mid, { value: "mid" });
    console.log(show(o, mid), show(o, "p0"), show(o, "p" + (n - 1)));
  }

  Object.defineProperty(o, "fixed", { value: 1, configurable: false, writable: false });
  attempt("same", () => Object.defineProperty(o, "fixed", { value: 1 }));
  attempt("other", () => Object.defineProperty(o, "fixed", { value: 2 }));
  Object.seal(o);
  attempt("sealed-redefine", () => Object.defineProperty(o, "p0", { value: n ? "s" : 0 }));
  attempt("sealed-new", () => Object.defineProperty(o, "zz", { value: 1 }));
  Object.freeze(o);
  attempt("frozen-same", () => Object.defineProperty(o, "5", { value: "5!" }));
  attempt("frozen-other", () => Object.defineProperty(o, "5", { value: 0 }));
  console.log(show(o, "5"), show(o, "p0"), Object.isFrozen(o), show(o, "fixed"));

  // a private field and a public key with its spelling; a redeclared field
  const s: any = fill(n, new Sub());
  Object.defineProperty(s, "#x", { value: "public", configurable: true, writable: true });
  Object.defineProperty(s, "#x", { value: "public2" });
  Object.defineProperty(s, "tag", { value: "redefined" });
  console.log(s.read(), s["#x"], s.tag, show(s, "tag"), Object.keys(s).slice(0, 3).join());

  // a mapped arguments object keeps its link to the parameter
  (function (a: number, b: number) {
    const args: any = fill(n, arguments);
    Object.defineProperty(args, "0", { value: 10 });
    Object.defineProperty(args, "1", { value: 20, writable: false });
    console.log(a, b, args[0], args[1], args.length);
  }).call(null, 1, 2);
}
