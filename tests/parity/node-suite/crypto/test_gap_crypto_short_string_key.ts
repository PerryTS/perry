// A short string (at most 5 ASCII bytes) as crypto key material. The key
// readers masked the value into an address and read the string's characters
// as a string header: `createPrivateKey("abc")` ended with SIGSEGV instead of
// throwing. Only whether each call throws is compared: the error codes differ
// by key backend.
import * as crypto from "node:crypto";
const S = (s: string): string => s.charAt(0) + s.slice(1);
const threw = (f: () => unknown): string => {
  try {
    f();
    return "returned";
  } catch {
    return "threw";
  }
};
for (const k of ["a", "abc", "abcde", S("abc")]) {
  console.log(
    JSON.stringify(k),
    threw(() => crypto.createPrivateKey(k)),
    threw(() => crypto.createPublicKey(k)),
    threw(() => crypto.publicEncrypt(k, Buffer.from("data"))),
  );
}
