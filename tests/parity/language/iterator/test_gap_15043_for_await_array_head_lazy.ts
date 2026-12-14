// #15043: `for await (const [a] of iter)` binds through the value's own
// iterator lazily -- one `next`, then `return` -- in a function body and at
// module level. Draining it first takes a second step, which throws here.
const log: string[] = [];

function inner(): any {
  let step = 0;
  return {
    [Symbol.iterator]() {
      return this;
    },
    next() {
      step++;
      log.push("next" + step);
      if (step === 1) return { value: 1, done: false };
      throw new Error("second step taken");
    },
    return() {
      log.push("return");
      return { done: true };
    },
  };
}

async function* outer(): any {
  yield inner();
}

async function inFunction(iter: any) {
  for await (const [a] of iter) {
    log.push("a=" + a);
  }
}

try {
  await inFunction(outer());
} catch (e: any) {
  log.push("threw " + e.message);
}
console.log("function:", log.join(","));
log.length = 0;

const iter: any = outer();
try {
  for await (const [a] of iter) {
    log.push("a=" + a);
  }
} catch (e: any) {
  log.push("threw " + e.message);
}
console.log("module:", log.join(","));
