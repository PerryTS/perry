// #12594: a throw out of a for-of body must reach the enclosing catch with
// the thrown value. Hono's RegExpRouter rethrows an UnsupportedPathError out
// of two nested for-of loops, and SmartRouter's catch received `undefined`,
// so its fallback to TrieRouter never ran and every request failed.
// #12594: 從 for-of 迴圈本體拋出的值,必須原樣抵達外層的 catch。

class PathError extends Error {}
const MARK = Symbol("mark");

function throwsError(): never {
  throw new PathError("p");
}

function arrayLoop(xs: string[]): void {
  for (const x of xs) throwsError();
}

function nestedArrayLoops(xs: string[], ys: string[]): void {
  for (const x of xs) for (const y of ys) throwsError();
}

function setLoop(s: Set<number>): void {
  for (const v of s) throw MARK;
}

function mapLoop(m: Map<string, number>): void {
  for (const [k, v] of m) throw MARK;
}

function* gen(): Generator<number> {
  yield 1;
  yield 2;
}

function generatorLoop(): void {
  for (const v of gen()) throw 42;
}

const closed: string[] = [];
const iterable = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() {
        return { value: i++, done: i > 3 };
      },
      return() {
        closed.push("return");
        return { value: undefined, done: true };
      },
    };
  },
};

function customLoop(): void {
  for (const v of iterable) {
    if (v === 1) throw "custom";
  }
}

// The Hono shape: a private method converts a module-level Symbol into an
// Error and rethrows it; the public method calls it from nested for-of loops.
class Router {
  #insert(path: string): void {
    throw MARK;
  }
  #insertPath(path: string): void {
    try {
      this.#insert(path);
    } catch (e) {
      throw e === MARK ? new PathError(path) : e;
    }
  }
  add(paths: string[], methods: string[]): void {
    for (const p of paths) for (const m of methods) this.#insertPath(p);
  }
}

function describe(e: unknown): string {
  if (e instanceof PathError) return "PathError " + e.message;
  if (typeof e === "symbol") return "symbol " + String(e.description);
  return typeof e + " " + String(e);
}

const cases: [string, () => void][] = [
  ["array", () => arrayLoop(["a", "b"])],
  ["nested arrays", () => nestedArrayLoops(["a"], ["b", "c"])],
  ["set", () => setLoop(new Set([1, 2]))],
  ["map", () => mapLoop(new Map([["k", 1]]))],
  ["generator", () => generatorLoop()],
  ["custom iterator", () => customLoop()],
  ["router", () => new Router().add(["/x/:id"], ["GET"])],
];

for (const [name, run] of cases) {
  try {
    run();
    console.log(name, "no throw");
  } catch (e) {
    console.log(name, describe(e));
  }
}
console.log("closed", closed.join(","));

// A catch that tests the class and rethrows otherwise, as SmartRouter does.
function smart(): string {
  for (let i = 0; i < 2; i++) {
    try {
      if (i === 0) new Router().add(["/a"], ["GET"]);
      return "router " + i;
    } catch (e) {
      if (e instanceof PathError) continue;
      throw e;
    }
  }
  return "none";
}
console.log(smart());
