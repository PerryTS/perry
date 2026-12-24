// A Proxy around a Proxy, at any depth, is an instance through the innermost target.
class Own {}
const wrap = (layers: number, value: any): any => {
  for (let i = 0; i < layers; i++) value = new Proxy(value, {});
  return value;
};
const kinds: [string, () => any, any][] = [
  ["Own", () => new Own(), Own],
  ["Map", () => new Map(), Map],
  ["Error", () => new Error("x"), Error],
  ["Date", () => new Date(0), Date],
];
for (const [name, make, C] of kinds) {
  const bound = C.bind(null);
  for (const layers of [16, 17, 32, 33, 200]) {
    const value = wrap(layers, make());
    console.log(name, layers, value instanceof C, value instanceof bound, value instanceof (bound.bind(null) as any));
  }
}
console.log(wrap(17, {}) instanceof Map, wrap(17, new Own()) instanceof Own, wrap(17, new Map()) instanceof Map);
