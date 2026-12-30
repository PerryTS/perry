import { inspect } from "node:util";

class Failure extends Error {}
const written = (error: any, properties: object = {}) => {
  error.stack = "custom stack";
  return Object.assign(error, properties);
};

console.log(written(new Error("m"), { cause: "c", [Symbol("s")]: 1 }));
console.log(written(new Failure("m"), { cause: "c", [Symbol("s")]: 1 }));
console.log(written(new Error("m", { cause: "why" }), { code: 1, [Symbol("s")]: 1 }));
console.log(written(new Failure("m", { cause: "why" }), { code: 1, [Symbol("s")]: 1 }));
console.log(written(new Error("m", { cause: undefined })), written(new Failure("m", { cause: undefined })));
console.log(written(new AggregateError([1, "two"], "m")), written(new Error("m"), { errors: [1] }));
const circular: any = written(new Error("m"));
circular.cause = circular;
console.log(circular);

// `message` and `name` that are no text.
const values: unknown[] = [5, null, undefined, "", "Other"];
for (const Kind of [Error, Failure]) {
  for (const value of values) {
    for (const key of ["message", "name"]) {
      const error: any = new Kind("m");
      delete error.stack;
      error[key] = value;
      console.log(key, value, error);
      error.stack = "Error: text\n    at place";
      console.log(error);
    }
  }
}

class Tagged extends Error {
  get [Symbol.toStringTag]() {
    return "Tag";
  }
}
const tagged: any = new Tagged("m");
tagged.stack = "Error: m\n    at place";
console.log(tagged, [tagged]);
