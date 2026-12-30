// A truthy third argument leaves prototypes out of the comparison.
import { isDeepStrictEqual } from "node:util";
import * as util from "node:util";

class First {
  a = 1;
}
class Second {
  a = 1;
}
const bare = () => Object.assign(Object.create(null), { a: 1 });

console.log(isDeepStrictEqual(new First(), new Second()), isDeepStrictEqual({ a: 1 }, bare()));
for (const skip of [true, 1, "yes", {}, false, 0, "", null, undefined] as any[]) {
  console.log(skip, isDeepStrictEqual(new First(), new Second(), skip), isDeepStrictEqual({ a: 1 }, bare(), skip));
}
console.log(isDeepStrictEqual([new First()], [new Second()], true));
console.log(isDeepStrictEqual(new Map([[1, new First()]]), new Map([[1, new Second()]]), true));
console.log(isDeepStrictEqual(new Set([new First()]), new Set([new Second()]), true));
// What is not a prototype still counts.
console.log(isDeepStrictEqual({ a: 1 }, { a: 2 }, true), isDeepStrictEqual([1], { 0: 1 }, true));
console.log(isDeepStrictEqual({ a: 1 }, { a: "1" }, true));

console.log(util.isDeepStrictEqual(new First(), new Second(), true));
const indirect = util.isDeepStrictEqual;
const args: [unknown, unknown, boolean] = [new First(), new Second(), true];
console.log(indirect(new First(), new Second(), true), isDeepStrictEqual(...args));
