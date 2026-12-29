// The package `fixture-binding` has the addon itself as its entry. It is reached
// from a CommonJS wrapper and through `createRequire`, whole and by its file.
import { AsyncLocalStorage, executionAsyncId, executionAsyncResource } from "node:async_hooks";
import { createRequire } from "node:module";
import viaWrapper from "fixture-wrapper";

const require = createRequire(import.meta.url);
const addon = require("fixture-binding");
console.log(viaWrapper === addon, require("fixture-binding/addon.node") === addon);
console.log(Object.keys(addon).join());
try {
  require("fixture-missing");
} catch (error) {
  console.log(error.code);
}

console.log("removeWrap", addon.removeWrap({}));
console.log("emptyString", JSON.stringify(addon.emptyString()));
console.log("workWithoutComplete", addon.workWithoutComplete());

const storage = new AsyncLocalStorage();
const receiver = { name: "receiver" };
storage.run("outer", () => {
  const before = executionAsyncId();
  addon.callWithoutContext(receiver, function () {
    console.log("inside", this === receiver, executionAsyncId(), storage.getStore());
    console.log("resource", executionAsyncResource() === receiver);
  });
  console.log("after", executionAsyncId() === before, storage.getStore());
  try {
    addon.callWithoutContext(receiver, () => {
      throw new Error("from the callback");
    });
  } catch (error) {
    console.log("thrown", error.message, executionAsyncId() === before, storage.getStore());
  }
});
