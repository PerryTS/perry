// A helper gets the module as an argument and replaces the member its caller
// names: in this file, in a CommonJS package, and in node:test.
import fs from "node:fs";
import path from "node:path";
import { mock } from "node:test";
import shimmer from "./fixtures/shimmer.cjs";

const missing = "/perry-no-such-file";
const calls: string[] = [];
function wrap(target: any, name: string) {
  const original = target[name];
  target[name] = function (...args: any[]) {
    calls.push(name);
    return original.apply(this, args);
  };
}
wrap(fs, "existsSync");
console.log(fs.existsSync(missing), calls.join());

shimmer.wrap(path, "basename", (original: any) => (p: string) => "<" + original(p) + ">");
console.log(path.basename("/a/b"), path.dirname("/a/b"));
shimmer.massWrap(path, ["extname"], () => () => "ext");
console.log(path.extname("a.b"));

const mocked = mock.method(fs, "accessSync", () => "mocked");
console.log(fs.accessSync(missing), mocked.mock.callCount());
mock.restoreAll();
try {
  fs.accessSync(missing);
} catch (error: any) {
  console.log(error.code);
}
