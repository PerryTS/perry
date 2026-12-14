import { readWorkerKey } from "./worker_cycle.ts";
export let early = "nothing";
try { early = readWorkerKey(); } catch (e) { early = (e as Error).name; }
export const WORKER_KEY = "worker key";
