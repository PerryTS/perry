import { parentPort } from "node:worker_threads";
import { CONT, LIMIT } from "./keys.ts";
const o: any = { [CONT]: LIMIT };
parentPort!.postMessage([CONT, o[CONT], Object.keys(o)]);
