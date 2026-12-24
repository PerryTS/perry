// `webcrypto` that another file exports again has its methods.
import { web } from "./fixtures/re-exports-webcrypto.ts";

console.log(typeof web.randomUUID());
