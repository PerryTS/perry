// Recursion through built-in functions only ends in a RangeError.
const caught = (name: string, run: () => unknown) => {
  try {
    run();
    console.log(name, "no throw");
  } catch (e: any) {
    console.log(name, e.name, e instanceof RangeError);
  }
};
caught("join", () => {
  const o: any = {};
  o.join = o.toString = Array.prototype.toString;
  String(o);
});
caught("toJSON", () => {
  const o: any = {};
  o.toJSON = JSON.stringify.bind(null, o);
  JSON.stringify(o);
});
caught("toLocaleString", () => {
  const o: any = {};
  o.toString = Object.prototype.toLocaleString;
  o.toLocaleString();
});
caught("flat", () => {
  const a: any[] = [];
  a.push(a);
  a.flat(Infinity);
});
caught("array of itself", () => {
  const o: any = { length: 1, join: Array.prototype.toString };
  o.toString = Array.prototype.toString;
  [o].join();
});
console.log([1, [2, [3]]].flat(2).join(), String([1, 2]));
