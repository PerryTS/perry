// Regression tests: Object enumeration + expando properties on Map/Set receivers.
function memoize(fn: any) {
  const memoized: any = (...args: any[]) => {
    const key = args[0];
    if (memoized.cache.has(key)) return memoized.cache.get(key);
    const v = fn(...args);
    memoized.cache.set(key, v);
    return v;
  };
  memoized.cache = new Map();
  return memoized;
}
const f = memoize((x: number) => x * 2);
f(1); f(2); f(1);
const K: any = f.cache;
console.log(typeof K === "object" ? JSON.stringify(Object.keys(K)) : "-");
console.log("cache works:", f.cache.get(1), f.cache.size);
