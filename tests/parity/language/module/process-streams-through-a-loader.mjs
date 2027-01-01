// `process` loaded by a function of node:module, by a literal and by a computed
// name, gives the streams that the global has.
import { createRequire } from "node:module";

const load = createRequire(import.meta.url);
const literal = load("process");
console.log(literal.stderr.fd, literal.stdout === process.stdout);

const name = ["node", "process"].join(":");
const computed = load(name);
console.log(computed.stdin.fd, computed.stderr === literal.stderr);
