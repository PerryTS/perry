// ECMA-262 27.2.4.1 ff.: a Promise combinator steps its iterable one value at
// a time, running PromiseResolve and `then` for a value before the next
// `next()` call. A step that throws closes the iterator (#16410).
const log: string[] = [];

function thenable(name: string) {
  return {
    get then() {
      log.push(name + ".then");
      return (resolve: (v: unknown) => void) => resolve(name);
    },
  };
}

function* values(tag: string) {
  log.push(tag + ":a");
  yield thenable(tag + "1");
  log.push(tag + ":b");
  yield thenable(tag + "2");
  log.push(tag + ":c");
}

for (const name of ["all", "allSettled", "any", "race"] as const) {
  log.length = 0;
  (Promise as any)[name](values(name));
  console.log(name, log.join(" "));
}

function counter(limit: number) {
  let i = 0;
  return {
    [Symbol.iterator]() {
      return this;
    },
    next() {
      log.push("next " + i);
      return i < limit ? { value: i++, done: false } : { value: undefined, done: true };
    },
    return() {
      log.push("return");
      return {};
    },
  };
}

class Logged extends Promise<unknown> {
  static resolve(v: unknown): any {
    log.push("resolve " + String(v));
    return super.resolve(v);
  }
}
log.length = 0;
Logged.all(counter(2)).then((v) => console.log("Logged.all", JSON.stringify(v)));
console.log("Logged.all steps", log.join(" "));

const arr: any = [10, 20];
arr[Symbol.iterator] = function () {
  return counter(2);
};
log.length = 0;
Logged.race(arr);
console.log("own iterator array", log.join(" "));

class Throwing extends Promise<unknown> {
  static resolve(v: unknown): any {
    throw new Error("boom " + String(v));
  }
}
for (const name of ["all", "allSettled", "any", "race"] as const) {
  const steps: string[] = [];
  log.length = 0;
  (Throwing as any)[name](counter(3)).then(null, (e: Error) =>
    console.log("Throwing." + name, e.message, steps.join(" ")),
  );
  steps.push(...log);
}

function* throwsAfterOne() {
  yield 1;
  throw new Error("from next");
}
Promise.all(throwsAfterOne()).then(null, (e: Error) => console.log("next threw", e.message));

const ownNext = {
  get next(): never {
    throw new Error("own next read");
  },
  *[Symbol.iterator]() {
    yield 5;
  },
};
Promise.all(ownNext).then(
  (v) => console.log("own next ignored", JSON.stringify(v)),
  (e: Error) => console.log(e.message),
);
