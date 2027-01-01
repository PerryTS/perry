// pop() and shift() read the elements they return or move through the chain,
// and see what an inherited getter did before they set the length.
const withPrototype = (values: any[], length: number, define: (proto: any) => void) => {
  const proto = Object.create(Array.prototype);
  define(proto);
  values.length = length;
  return Object.setPrototypeOf(values, proto) as any[];
};
const attempt = (name: string, values: any[], method: "pop" | "shift") => {
  try {
    values[method]();
    console.log(name, method, "no throw");
  } catch (error) {
    console.log(name, method, error instanceof TypeError, values.length);
  }
};

const one = (proto: any) => {
  proto[1] = 1;
};
const popped = withPrototype([0], 2, one);
console.log("inherited pop", popped.pop(), popped.length, popped[1], Object.hasOwn(popped, 1));
const shifted = withPrototype([0], 2, one);
console.log("inherited shift", shifted.shift(), shifted.length, shifted[0], Object.hasOwn(shifted, 0));

const holey: any[] = [];
holey[0] = 0;
holey[3] = 3;
console.log("holey shift", holey.shift(), holey.length, holey[0], holey[2], 0 in holey);
holey.length = 1;
console.log("holey shift", holey.shift(), holey.length);

for (const method of ["pop", "shift"] as const) {
  let calls = 0;
  const frozen: any[] = withPrototype([], 1, (proto) =>
    Object.defineProperty(proto, "0", {
      get() {
        calls++;
        Object.freeze(frozen);
        return 7;
      },
    }),
  );
  attempt("frozen", frozen, method);
  const fixedLength: any[] = withPrototype([], 1, (proto) =>
    Object.defineProperty(proto, "0", {
      get() {
        calls++;
        Object.defineProperty(fixedLength, "length", { writable: false });
        return 8;
      },
    }),
  );
  attempt("fixed length", fixedLength, method);
  console.log(method, "getter calls", calls);
}
