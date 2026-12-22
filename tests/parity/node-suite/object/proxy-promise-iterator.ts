// GetIterator must observe exactly one trap per call, even for an Array target.
let reads = 0;
function wrap(target: any): any {
  return new Proxy(target, {
    get(t, key, receiver) {
      if (key !== Symbol.iterator) return Reflect.get(t, key, receiver);
      reads++;
      return function* () { yield 11; yield 12; };
    },
  });
}
const object = wrap({});
const array = wrap([99]);
Promise.all(object).then(v => console.log("all", v.join()));
Promise.allSettled(array).then(v => console.log("settled", JSON.stringify(v)));
Promise.any(object).then(v => console.log("any", v));
Promise.race(array).then(v => console.log("race", v));
console.log("gets", reads);
const abrupt = new Proxy({}, { get() { throw new Error("trap"); } });
Promise.all(abrupt as any).catch(e => console.log("caught", e.message));
