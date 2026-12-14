import { parentPort } from "node:worker_threads";
import { WORKER_KEY, early } from "./worker_cycle_key.ts";
export function readWorkerKey(): string { return WORKER_KEY; }
parentPort!.postMessage([early, readWorkerKey(), ({ [WORKER_KEY]: 1 } as any)["worker key"]]);
