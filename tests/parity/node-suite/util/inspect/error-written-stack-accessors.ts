import { inspect } from "node:util";

class Failure extends Error {}
const thrower = () => {
  throw new Error("no");
};
const descriptors: PropertyDescriptor[] = [
  { get: () => 42 },
  { get: () => [1] },
  { get: thrower },
  { value: 1 },
  { value: [1] },
  { value: undefined },
];

for (const make of [() => new Error("boom") as any, () => new Failure("boom") as any]) {
  // `cause` prints without being enumerable, `errors` when it is an Array.
  for (const key of ["cause", "errors"]) {
    for (const descriptor of descriptors) {
      const error = make();
      error.stack = "written";
      Object.defineProperty(error, key, descriptor);
      console.log(key, error);
    }
    const shown = make();
    shown.stack = "written";
    Object.defineProperty(shown, key, { get: () => [1] });
    console.log(inspect(shown, { getters: true }));
  }

  // A getter that throws stays a property, and leaves no headline.
  for (const key of ["message", "name"]) {
    for (const stack of ["written", "", 1]) {
      const error = make();
      error.stack = stack;
      Object.defineProperty(error, "cause", { value: "hidden", configurable: true });
      Object.defineProperty(error, key, { enumerable: true, get: thrower });
      console.log(key, stack, error);
    }
  }

  // A stack captured again after a delete.
  const again = make();
  delete again.stack;
  again.message = "later";
  again.code = 1;
  console.log(again);
  Error.captureStackTrace(again);
  const text = inspect(again);
  console.log(/^(Failure \[Error\]|Error): later/.test(text), /stack: /.test(text), text.includes("code: 1"));
}

// `compact: true` also holds for a `stack` that is an object.
for (const stack of [{ a: 1 }, [1, { b: 2 }]] as any[]) {
  const error = new Error("boom");
  error.stack = stack;
  console.log(inspect(error, { compact: true }), inspect(error));
}

// The getter of `errors` replaces or deletes the property it is.
for (const make of [() => new Error("boom") as any, () => new Failure("boom") as any]) {
  for (const act of ["replace", "delete"]) {
    const error = make();
    error.stack = "written";
    Object.defineProperty(error, "errors", {
      configurable: true,
      get() {
        delete error.errors;
        if (act === "replace") Object.defineProperty(error, "errors", { value: [1] });
        return [2];
      },
    });
    console.log(act, error);
  }
}
