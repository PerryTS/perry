// A write after final() with no 'error' listener: the error is unhandled,
// so the process exits with it before 'close'.
import { createMac } from "node:crypto";

const mac = createMac("hmac", Buffer.alloc(32), { digest: "sha256" });
mac.final();
mac.on("close", () => console.log("close"));
console.log("write:", mac.write("x"));
