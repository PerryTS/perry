import { parentPort } from "node:worker_threads";
import { beforeKeys, countKeys, early, hostOf } from "./shared.ts";

parentPort!.postMessage([beforeKeys, early({ a: 1 }), countKeys({ a: 1, b: 2 }), hostOf("http://a.b/")]);
