// Built-in and module cases from legacy-web issues closed when `--target web`
// moved to the web runtime: #15119 #15135 #15249 #15270 #15307 #15322 #15330
// #15458 #16497 #16589.
import path from "node:path";
import crypto from "node:crypto";
import os from "node:os";
import util from "node:util";
import url from "node:url";
import data from "./legacy-data.json" with { type: "json" };

class SubPromise extends Promise<number> {}
class SubArray extends Array<number> {}
class SubMap extends Map<string, number> {}
console.log("15119", typeof SubPromise.resolve, typeof SubPromise.all, typeof SubArray.from,
  SubArray.isArray(new SubArray()), SubArray.of(1, 2) instanceof SubArray, typeof (SubMap as any).groupBy);

const sub = SubArray.from([1, 2, 3]) as SubArray;
console.log("15135", sub instanceof SubArray, sub.slice(1) instanceof SubArray,
  sub.map(x => x) instanceof SubArray, sub.filter(x => x > 1) instanceof SubArray);

const k = {};
const ws = new WeakSet([k]);
const before = [ws.has(k), ws.has({}), ws instanceof WeakSet];
ws.delete(k);
console.log("15249", ...before, ws.has(k));

const withCause = new Error("m", { cause: 42 });
const agg = new AggregateError([new Error("x"), 1], "agg");
console.log("15270", withCause.cause, agg instanceof AggregateError, agg.errors.length, agg.message, agg.name);

console.log("15307", path.sep, path.normalize("/a//b/../c"), path.relative("/a/b", "/a/c/d"),
  JSON.stringify(path.parse("/x/y.txt")), path.format({ dir: "/x", base: "y.txt" }),
  path.win32.join("a", "b"), path.posix.basename("/q/w.e", ".e"), path.join("a", "..", "b"));

console.log("15322", typeof crypto, typeof crypto.randomUUID, typeof os, typeof util.format, typeof url.URL);

console.log("15330", Array.isArray([1]), Array.of(1, 2).length, Array.isArray(new SubArray()));

const a = 10n, b = BigInt(5);
let c = 1n;
c++;
console.log("15458", typeof a, String(a + b), String(a * b), String(a ** 20n), String(BigInt.asIntN(8, 255n)),
  String(c), a > b, -a < 0n);

console.log("16589", typeof data, (data as any).name, (data as any).n);
