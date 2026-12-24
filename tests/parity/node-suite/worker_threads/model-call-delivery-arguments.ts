import { Worker } from "node:worker_threads";
const w = new Worker("require('node:worker_threads').parentPort.postMessage(3); throw Error('worker')", {eval: true});
w.on("message", function(msg) { console.log("message", arguments.length, msg); });
w.on("error", function(e) { console.log("error", arguments.length, e.message); });
