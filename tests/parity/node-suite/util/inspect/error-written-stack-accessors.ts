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

for (const make of [() => new Error("old") as any, () => new Failure("old") as any]) {
  // The getter of `name` changes the message before the headline reads it.
  const renamed = make();
  renamed.stack = "";
  Object.defineProperty(renamed, "name", {
    get() {
      renamed.message = "new";
      return "Error";
    },
  });
  console.log(renamed);

  // An inspect hook of the stack that throws leaves the tag alone.
  const hooked = make();
  hooked.stack = { [inspect.custom]: thrower };
  console.log(hooked, [hooked]);
  hooked.stack = { child: { [inspect.custom]: thrower } };
  const parent: any[] = [hooked];
  parent.push(parent);
  console.log(inspect(parent).startsWith("<ref *1>"));

  // Whether a revoked Proxy is an Array cannot be told.
  const proxied = make();
  proxied.stack = "written";
  const { proxy, revoke } = Proxy.revocable([], {});
  revoke();
  Object.defineProperty(proxied, "errors", { value: proxy });
  console.log(proxied);

  // The getter of `errors` runs before the other properties are read.
  for (const enumerable of [false, true]) {
    const error = make();
    error.stack = "written";
    error.after = 1;
    let reads = 0;
    Object.defineProperty(error, "errors", {
      enumerable,
      get() {
        reads++;
        error.after = 2;
        return [];
      },
    });
    console.log(inspect(error), reads);
  }

  // `cause` comes before `errors`, in whatever order they were defined.
  const both = make();
  both.stack = "written";
  Object.defineProperty(both, "errors", { value: [1] });
  Object.defineProperty(both, "cause", { value: 2 });
  console.log(both);
}
