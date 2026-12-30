// The reactions of a Promise subclass settle their capability after the
// handler returns, however much the handler allocated.
class Task<T> extends Promise<T> {}

function work(): number {
  let rows = 0;
  for (let i = 0; i < 40; i++) {
    const batch: object[] = [];
    for (let j = 0; j < 20000; j++) batch.push({ j });
    rows += batch.length;
  }
  return rows;
}

console.log("then", await Task.resolve(1).then(() => work()));
console.log("catch", await Task.reject(1).catch(() => work()));
console.log("finally", await Task.resolve(7).finally(() => void work()));
try {
  await Task.resolve(1).then(() => {
    throw new Error("after " + work());
  });
} catch (error) {
  console.log("throw", (error as Error).message);
}

// A `then` accessor on the prototype runs inside `await`.
class Lazy<T> extends Promise<T> {}
let reads = 0;
Object.defineProperty(Lazy.prototype, "then", {
  configurable: true,
  get() {
    reads++;
    work();
    return Promise.prototype.then;
  },
});
async function readTwice(): Promise<string> {
  const first = await Lazy.resolve({ name: "first" });
  const second = await Lazy.resolve({ name: "second" });
  return first.name + " " + second.name;
}
console.log("accessor", await readTwice(), reads > 0);
