// Each `{}` is born empty and takes its own keys, whatever the ones before it took.
const grow = (i: number) => {
  const e: any = {};
  if (i & 1) e.a = i;
  if (i & 2) e["b" + (i & 3)] = [i];
  if (i & 4) e[i] = 1;
  return e;
};
for (let i = 0; i < 4000; i++) {
  const e = grow(i);
  if (i % 500 < 8) console.log(i, JSON.stringify(e), Object.keys(e).length);
}

const { a = 1, b: { c = 2 } = {} as any, ...rest } = {} as any;
console.log(a, c, rest);
console.log(Object.getPrototypeOf({}) === Object.prototype);
