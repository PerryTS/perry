// Regression coverage for the first #6764 async_hooks parity increment: constructor/prototype
// metadata and reflective prototype calls.
import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";

function metadata(entries: Array<[string, unknown]>) {
  return entries
    .map(([name, value]) =>
      typeof value === "function"
        ? `${name}:${(value as Function).name}/${(value as Function).length}`
        : `${name}:missing`,
    )
    .join("|");
}

console.log(
  "storage:",
  metadata([
    ["constructor", AsyncLocalStorage],
    ["run", AsyncLocalStorage.prototype.run],
    ["getStore", AsyncLocalStorage.prototype.getStore],
    ["enterWith", AsyncLocalStorage.prototype.enterWith],
    ["exit", AsyncLocalStorage.prototype.exit],
    ["disable", AsyncLocalStorage.prototype.disable],
  ]),
);
console.log(
  "resource:",
  metadata([
    ["constructor", AsyncResource],
    ["asyncId", AsyncResource.prototype.asyncId],
    ["triggerAsyncId", AsyncResource.prototype.triggerAsyncId],
    ["emitDestroy", AsyncResource.prototype.emitDestroy],
    ["runInAsyncScope", AsyncResource.prototype.runInAsyncScope],
    ["bind", AsyncResource.prototype.bind],
  ]),
);

const storage = new AsyncLocalStorage<string>();
const storageResult = AsyncLocalStorage.prototype.run.call(
  storage,
  "ctx",
  (a: number, b: number) => `${storage.getStore()}:${a + b}`,
  2,
  3,
);
console.log("storage call:", storageResult);

const resource = new AsyncResource("fixture");
const resourceResult = AsyncResource.prototype.runInAsyncScope.call(
  resource,
  (a: number, b: number) => a + b,
  null,
  4,
  5,
);
console.log("resource call:", resourceResult);
console.log(
  "foreign no-op:",
  AsyncLocalStorage.prototype.enterWith.call({}, "value"),
  AsyncLocalStorage.prototype.disable.call({}),
);
