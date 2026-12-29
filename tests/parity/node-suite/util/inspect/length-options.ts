// `maxArrayLength` and `breakLength`: arrays, Maps and Sets past the limit, and
// the line an object, a Map or a Set still fits on.
import { format, formatWithOptions, inspect } from "node:util";

const big = Array.from({ length: 150 }, (_, i) => i);
const wide = { first: "x".repeat(30), second: ["y".repeat(30)], third: 3 };

console.log(big);
console.log("text", new Set(big));
console.log(new Map(big.map((n) => [n, String(n)])));
console.log(Array(101).fill("abc"), Array(100).fill(7));
console.log({ list: big });
console.log(format("%O", big), format("%s", big));
console.dir(big);
console.error(big.slice(0, 101));

for (const maxArrayLength of [0, 1, 6, 100, 149, -1, null, Infinity]) {
  const options = { maxArrayLength };
  console.log(maxArrayLength);
  console.log(inspect(big, options));
  console.log(inspect(new Set([1, 2, 3]), options), inspect(new Map([[1, 2], [3, 4]]), options));
  console.log(inspect({ a: { b: ["p", "q", "r"], s: new Set("abc") } }, options));
  console.log(inspect(new Int32Array(8), options), inspect(new Uint8Array(8), options));
}
for (const maxArrayLength of [0, 2, 60, Infinity]) {
  console.log(inspect(new Uint8Array(70).buffer, { maxArrayLength }));
}
const bytes = new Uint8Array(70).buffer;
console.log(bytes, { nested: bytes }, new DataView(bytes), inspect({ bytes }, { depth: 0 }));
const sparse: number[] = [];
sparse[5] = 1;
sparse[200] = 2;
console.log(inspect(sparse, { maxArrayLength: 2 }), inspect(sparse));
const named: any = [1, 2, 3];
named.x = 1;
console.log(inspect(named, { maxArrayLength: 1 }));
console.log(formatWithOptions({ maxArrayLength: 2 }, "%O %s", big, big));
console.dir(big, { maxArrayLength: 4 });
const anyConsole: any = console;
anyConsole.dir(big, { maxArrayLength: 4 });
anyConsole.dir({ a: { b: 1 } }, { depth: 0 });
anyConsole.dir({ [inspect.custom]: () => "hook" });
anyConsole.dir();

for (const breakLength of [0, 1, 40, 77, 78, 79, 80, 81, 100, 120, 500, Infinity]) {
  const options = { breakLength };
  console.log(breakLength);
  console.log(inspect(wide, options));
  console.log(inspect({ a: { b: wide } }, options));
  console.log(inspect([wide, wide], options));
  console.log(inspect(new Map<any, any>([["k", wide], [wide, 1]]), options));
  console.log(inspect(new Set<any>([wide, "z".repeat(40)]), options));
  console.log(inspect(big.slice(0, 40), options));
}
console.dir(wide, { breakLength: 200 });
console.log(formatWithOptions({ breakLength: 200 }, "%O", wide));

// The width counts the nesting, and characters, not bytes.
for (let n = 55; n < 72; n++) {
  const text = "w".repeat(n);
  console.log({ a: text });
  console.log({ o: { a: text } }, { o: { p: { a: text } } });
  console.log(new Set([text]), { s: new Map([[1, text]]) }, [{ a: text }]);
  console.log({ a: "é".repeat(n) });
}
console.log(new Set([1, 2, 3, 4, 5, 6, 7, 8]), new Map(big.slice(0, 8).map((n) => [n, n])));
class Lines {
  [inspect.custom]() {
    return "one\ntwo";
  }
}
console.log(new Map([["k", new Lines()]]), new Set([new Lines()]), { a: new Map([["k", wide]]) });

const long = "x".repeat(40);
class Plot {
  name = "x".repeat(30);
}
const lineValues: any[] = [
  { a: long, b: 1 },
  { a: "x".repeat(60) },
  new Map([["k", "x".repeat(50)]]),
  new Set([long]),
  new Plot(),
  [long, 1],
  [1, 2, 3, 4, 5, 6, 7, 8],
  { a: { b: { c: {} } } },
];
for (const options of [{ compact: true }, { compact: true, breakLength: 60 }, { compact: 3, breakLength: 60 }]) {
  for (const value of lineValues.slice(options.breakLength ? 2 : 0)) {
    console.log(inspect(value, options));
  }
}
console.log(inspect({ a: long, b: 1 }, { compact: true, breakLength: 60 }));
console.log(inspect({ a: long, b: 1 }, { compact: 3, breakLength: 60 }));
for (const length of [54, 55]) {
  const text = "x".repeat(length);
  for (const value of [{ a: text }, [text]]) {
    console.log(inspect(value, { compact: true, breakLength: 60 }));
  }
}
anyConsole.dir({ a: "x".repeat(60) }, { compact: true });

const unlimited: any[] = [
  { breakLength: NaN },
  { maxArrayLength: NaN },
  { breakLength: undefined },
  { maxArrayLength: undefined },
];
for (const options of unlimited) {
  for (const value of [...lineValues, big.slice(0, 20), [], new Set([1, 2]), new Map([[1, 2]])]) {
    console.log(inspect(value, options));
  }
}

// A limit of NaN hides every byte of an ArrayBuffer, and names no rest.
for (const maxArrayLength of [NaN, undefined, 0, 1]) {
  console.log(inspect(bytes, { maxArrayLength }), inspect(new DataView(new ArrayBuffer(2)), { maxArrayLength }));
}

// `%s` always groups as `compact: 3` does; `%O` follows the option.
const eight = big.slice(0, 8);
for (const compact of [true, false, 3]) {
  console.log(formatWithOptions({ compact }, "%s %s %O", eight, { a: 1, b: eight }, eight));
}

// Aligning the "more items" entry and a named key reads no getter.
let reads = 0;
const withGetter = (length: number, index: number): any => {
  const list = big.slice(0, length);
  const get = () => {
    reads++;
    throw new Error("read");
  };
  return Object.defineProperty(list, index, { get, enumerable: true });
};
const keyed = withGetter(3, 2);
keyed.x = 1;
console.log(inspect(withGetter(2, 1), { maxArrayLength: 1, getters: false }));
console.log(inspect(keyed, { maxArrayLength: 1, getters: false }), inspect(keyed), reads);

// A length that is no number is converted to one.
const written: any[] = ["101", "2", " 3 ", "", "abc", true, false];
for (const length of written) {
  console.log(inspect(big.slice(0, 101), { maxArrayLength: length }), inspect(new Set([1, 2, 3, 4]), { maxArrayLength: length }));
}
for (const length of ["10", "200", "abc", "", true, null] as any[]) {
  console.log(inspect({ a: 1, b: 2, c: 3 }, { breakLength: length }), inspect(eight, { breakLength: length }));
}

// A limit keeps its fraction, and one above any length shows everything.
const items: any[] = [
  [1, 2, 3],
  [1, , 3, , 5],
  [, , 3, 4],
  new Map([[1, 2], [3, 4], [5, 6]]),
  new Set([1, 2, 3]),
  new Uint8Array(3).buffer,
  big.slice(0, 12),
];
for (const maxArrayLength of [0.5, 1.5, 2.5, 2.999, 7.5, 4294967294, 4294967295, 1e300]) {
  for (const item of items) console.log(maxArrayLength, inspect(item, { maxArrayLength }));
  console.log(inspect(wide, { breakLength: maxArrayLength }));
}

// The getter of a length runs once, and a Number object counts as its number.
let lengthReads = 0;
const counted = {
  get maxArrayLength() {
    lengthReads++;
    // Allocates, so what is inspected has to survive a collection.
    return Array.from({ length: 200 }, (_, i) => ({ i })).length / 100;
  },
  get breakLength() {
    lengthReads++;
    return 20;
  },
};
console.log(inspect([wide, 2, 3], counted), lengthReads);
console.log(formatWithOptions(counted, [1, 2, 3], wide), lengthReads > 1);
console.dir([1, 2, 3], counted);
console.log(inspect([1, 2, 3], { maxArrayLength: new Number(2) as any }));
console.log(inspect(wide, { breakLength: new Number(300) as any }));
try {
  inspect([1], { get maxArrayLength(): number { throw new Error("read"); } });
} catch (error) {
  console.log((error as Error).message);
}
