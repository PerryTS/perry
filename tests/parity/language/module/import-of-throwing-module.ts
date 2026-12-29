// `import()` of a module whose body throws gives a rejected promise, also in a
// program without top-level await, and every import rejects with the same error (#17436).
const seen: unknown[] = [];

function load(label: string): Promise<void> {
  let promise: Promise<unknown>;
  try {
    promise = import("./fixtures/import_throwing_body.ts");
  } catch (e) {
    console.log(label, "threw", (e as Error).message);
    return Promise.resolve();
  }
  return promise.then(
    () => console.log(label, "resolved"),
    (e) => {
      seen.push(e);
      console.log(label, "rejected", e.name, e.message, seen[0] === e);
    },
  );
}

load("first").then(() => load("second"));
console.log("after the call");
