// A module holds the URL of a worker entry that imports the module back: in both threads its
// functions read the consts that hold builtins, before the declarations and after them.
import { Worker } from "node:worker_threads";
import { beforeKeys, countKeys, early, entryUrl, hostOf } from "./fixtures/builtin_alias_worker/shared.ts";

console.log("main", beforeKeys, early({ a: 1 }), countKeys({ a: 1 }), hostOf("http://c.d/"));
const worker = new Worker(entryUrl);
worker.on("message", (message) => console.log("worker", JSON.stringify(message)));
worker.on("exit", (code) => console.log("exit", code));
