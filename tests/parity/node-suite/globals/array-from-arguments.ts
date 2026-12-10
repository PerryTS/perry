// Array.from(arguments) (ECMA-262 23.1.2.1): index k holds arguments[k],
// shift() moves the rest down, a short call gives a short copy, a spread
// hole is an undefined argument, a write through arguments reaches the copy,
// a replaced @@iterator reaches a spread call, a deleted one makes
// Array.from read it as an array-like. nodemailer's `assign` is the last case.
function pos(..._r: any[]) {
  const a = Array.from(arguments);
  return a.map((v) => typeof v + ":" + String(v)).join(",");
}
function first(..._r: any[]) {
  const a: any[] = Array.from(arguments);
  const t = a.shift();
  return [t, a.length, a[0], a[1]].map(String).join("|");
}
function fewer(x?: any, y?: any) {
  const a = Array.from(arguments);
  return a.length + ":" + String(a[0]) + ":" + String(a[1]) + ":" + String(x) + String(y);
}
function writes(..._r: any[]) {
  (arguments as any)[0] = "w";
  return Array.from(arguments).join(",");
}
function callSpread(..._r: any[]) {
  (arguments as any)[Symbol.iterator] = function* () {
    yield "cs";
  };
  const f = function (this: any, ...xs: any[]) {
    return xs.join(",");
  };
  return f.call(null, ...(arguments as any));
}
function noIter(..._r: any[]) {
  delete (arguments as any)[Symbol.iterator];
  return Array.from(arguments).join(",");
}
function assign(..._a: any[]) {
  let args = Array.from(arguments);
  let target = args.shift() || {};
  args.forEach((source: any) => {
    Object.keys(source || {}).forEach((key) => {
      target[key] = source[key];
    });
  });
  return target;
}
const holes: any[] = [1, , 3];
console.log(pos(1, "a", null, undefined, true));
console.log(pos());
console.log(first(1, 2, 3));
console.log(first());
console.log(fewer(1));
console.log(fewer());
console.log(pos(...holes));
console.log(writes(1, 2));
console.log(callSpread(5, 6));
console.log(noIter(3, 4));
console.log(JSON.stringify(assign(false, { a: 1 }, { b: 2 }, null)));
const t = { z: 0 };
console.log(JSON.stringify(assign(t, { a: 1 })), assign(t) === t);
