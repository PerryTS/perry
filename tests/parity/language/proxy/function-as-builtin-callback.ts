// A Proxy around a function is a callback of the language's builtins too, and
// is called through its `apply` trap.
const attempt = (label: string, f: (calls: { n: number }) => unknown) => {
  const calls = { n: 0 };
  try {
    console.log(label, JSON.stringify(f(calls)), "trapped", calls.n);
  } catch (e: any) {
    console.log(label, "threw", e.name);
  }
};
const traced = (calls: { n: number }, target: any): any =>
  new Proxy(target, {
    apply(f, receiver, args) {
      calls.n++;
      return Reflect.apply(f, receiver, args);
    },
  });
const text = '{"a":1,"secret":2,"in":[{"secret":3}]}';
const hide = (key: string, value: unknown) => (key === "secret" ? undefined : value);
const holder = function (this: any, key: string, value: unknown) {
  return key === "a" ? Object.keys(this).length : value;
};
const parse: any = JSON.parse;
const stringify: any = JSON.stringify;
attempt("stringify", (c) => JSON.stringify(JSON.parse(text), traced(c, hide)));
attempt("stringify indented", (c) => JSON.stringify(JSON.parse(text), traced(c, hide), 1));
attempt("stringify this", (c) => JSON.stringify({ a: 1, b: 2 }, traced(c, holder)));
attempt("stringify undefined", (c) => JSON.stringify(undefined, traced(c, () => 1)));
attempt("stringify as value", (c) => stringify({ a: 1, secret: 2 }, traced(c, hide)));
attempt("stringify no function", () => JSON.stringify({ a: 1 }, new Proxy({}, {}) as any));
attempt("parse", (c) => JSON.parse(text, traced(c, hide)));
attempt("parse this", (c) => JSON.parse('{"a":1,"b":2}', traced(c, holder)));
attempt("parse as value", (c) => parse(text, traced(c, hide)));
attempt("parse no function", () => JSON.parse('{"a":1}', new Proxy({}, {}) as any));
attempt("Array.from", (c) => Array.from([1, 2], traced(c, (x: number) => x * 2)));
attempt("Array.from this", (c) =>
  Array.from({ length: 2 }, traced(c, function (this: any) { return this.k; }), { k: 3 }));
attempt("Array.from no function", () => Array.from([1], new Proxy({}, {}) as any));
