// `node:inspector/promises` exports what `node:inspector` exports; only its
// `Session` is another class.
import * as callbacks from "node:inspector";
import * as promises from "node:inspector/promises";
import promisesDefault, { close, open, url, waitForDebugger } from "node:inspector/promises";

const a = callbacks as any;
const b = promises as any;
const d = promisesDefault as any;
for (const key of ["close", "open", "url", "waitForDebugger", "console", "Network", "Session"]) {
  console.log(key, key in b, typeof b[key], a[key] === b[key], b[key] === d[key]);
}
console.log(close === a.close, open === a.open, url === a.url, waitForDebugger === a.waitForDebugger);
console.log(promises.url(), url(), typeof promises.close());
