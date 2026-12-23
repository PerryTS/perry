// GetIterator over a URLSearchParams calls the `[Symbol.iterator]` the value
// has: a subclass's own, one put on the object, or a replaced prototype one.
const pairs = (label: string, value: any) => {
  const walked: any[] = [];
  for (const pair of value) walked.push(pair);
  const [first] = value;
  console.log(label, JSON.stringify([...value]), JSON.stringify(walked), JSON.stringify(first));
  console.log(label, JSON.stringify(Array.from(value)), JSON.stringify([0, ...value, 1]), Math.max(...[...value].map((pair: any) => +pair[1])));
  console.log(label, JSON.stringify([...new Map(value)]), JSON.stringify(Object.fromEntries(value)), new Set(value).size);
  function* delegate() { yield* value; }
  console.log(label, JSON.stringify([...delegate()]));
};

class Own extends URLSearchParams {
  [Symbol.iterator](): any { return [["z", "9"]][Symbol.iterator](); }
}
class Generator extends URLSearchParams {
  *[Symbol.iterator](): any { yield ["g", "8"]; yield* super[Symbol.iterator](); }
}
class Inherits extends URLSearchParams {}
console.log(JSON.stringify([...new Own("a=1")]));
pairs("plain", new URLSearchParams("a=1&b=2"));
pairs("url", new URL("http://host/?x=7&x=8").searchParams);
pairs("own", new Own("a=1"));
pairs("generator", new Generator("a=1"));
pairs("inherits", new Inherits("a=1&c=3"));
const own: any = new Own("a=1");
console.log(own.toString(), own.size, JSON.stringify([...own.entries()]), JSON.stringify([...own.keys()]));

const defined: any = new URLSearchParams("q=1");
Object.defineProperty(defined, Symbol.iterator, { value: function* () { yield ["d", "5"]; } });
pairs("defined", defined);

const missing: any = new URLSearchParams("q=1");
missing[Symbol.iterator] = undefined;
for (const use of [() => [...missing], () => Object.fromEntries(missing), () => { for (const _ of missing); }]) {
  try { use(); console.log("no error"); } catch (error: any) { console.log(error.name); }
}

const prototype: any = URLSearchParams.prototype;
const intrinsic = prototype[Symbol.iterator];
prototype[Symbol.iterator] = function* () { yield ["patched", "1"]; };
pairs("patched", new URLSearchParams("a=1"));
pairs("patched subclass", new Inherits("a=1"));
prototype[Symbol.iterator] = intrinsic;
pairs("restored", new URLSearchParams("a=1"));
