// The named import `webcrypto` is the object that `crypto.webcrypto` reads.
import { webcrypto, webcrypto as web } from "node:crypto";

const random = web.randomUUID;
console.log(typeof webcrypto.randomUUID(), webcrypto.randomUUID() === webcrypto.randomUUID());
console.log(typeof random.call(webcrypto));
console.log(webcrypto.getRandomValues(new Uint8Array(4)).length);
