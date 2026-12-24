// The named import `subtle` has its methods without a read of `webcrypto`.
import { subtle } from "node:crypto";

const digest = await subtle.digest("SHA-1", new Uint8Array([97]));
console.log(Buffer.from(digest).toString("hex"));
