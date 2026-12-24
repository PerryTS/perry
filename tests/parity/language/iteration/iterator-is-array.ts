// The same array can play either role. Only the iterable uses @@iterator.
const itArr: any = [10, 20];
let n = 0;
itArr.next = function () {
  return n++ < 1 ? { value: this.length, done: false } : { value: 0, done: true };
};
const src: any = { [Symbol.iterator]() { return itArr; } };
const [z1, z2] = src;
console.log("iter-is-array", z1, z2);
const [y1, y2] = itArr;
console.log("array-with-next", y1, y2);

let reads = 0;
let closes = 0;
function source(first: any, second: any): any {
  return {
    [Symbol.iterator]() {
      const it: any = [["a", 90], ["b", 91]];
      let i = 0;
      Object.defineProperty(it, "next", {
        get() {
          reads++;
          return function () {
            if (this !== it) throw new Error("wrong receiver");
            if (i === 2) return { done: true };
            return { done: false, value: i++ === 0 ? first : second };
          };
        }
      });
      it.return = function () {
        closes++;
        return { done: true };
      };
      return it;
    }
  };
}

const values = source(3, 4);
const [one] = values;
console.log("early", one, reads, closes);
const [start, ...rest] = values;
console.log("rest", start, rest.join(","), reads, closes);
const seen: number[] = [];
for (const x of values) seen.push(x);
console.log("for-of", seen.join(","), reads);
console.log("spread", [...values].join(","), reads);
function pair(a: number, b: number) { return a + b; }
console.log("call", pair(...values), reads);
console.log("from", Array.from(values).join(","), reads);
function* delegate() { yield* values; }
console.log("yield*", [...delegate()].join(","), reads);
const set = new Set(values);
console.log("set", set.size, set.has(4), reads);
const map = new Map(source(["a", 5], ["b", 6]));
console.log("map", map.get("a"), map.get("b"), reads);

const overridden: any = [["unused", 0]];
overridden[Symbol.iterator] = source(["k", 8], ["l", 9])[Symbol.iterator];
console.log("overridden", new Map(overridden).get("k"), new Set(overridden).size, reads);

let order = "";
const ordered: any = [10, 20];
let finished = false;
ordered.next = function () {
  const done = finished;
  finished = true;
  return {
    get done() { order += "d"; return done; },
    get value() { order += "v"; return 7; }
  };
};
const orderedSrc: any = { [Symbol.iterator]() { return ordered; } };
console.log("order", [...orderedSrc].join(","), order);

const bad: any = [1];
bad.next = () => 42;
try {
  const [x] = { [Symbol.iterator]() { return bad; } } as any;
  console.log("unexpected", x);
} catch (e) {
  console.log("invalid", e instanceof TypeError);
}

Promise.all(values).then(xs => console.log("all", xs.join(","), reads, closes));
