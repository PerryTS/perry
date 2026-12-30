import { createRequire } from "node:module";
import { parentPort } from "node:worker_threads";

const require = createRequire(import.meta.url);
parentPort.postMessage(require("fixture-self-registered").answer);
