// `write` and `end` of a Hash and an Hmac refuse an unknown encoding; `update` reads it as utf8.
import crypto from "node:crypto";

const makers: Record<string, () => any> = {
  hash: () => crypto.createHash("sha1"),
  hmac: () => crypto.createHmac("sha1", "key"),
};
for (const [name, make] of Object.entries(makers)) {
  for (const encoding of ["nope", "buffer", "a\ud800b", 5, {}, "", null, "HEX"]) {
    for (const method of ["write", "end", "update"]) {
      const stream = make();
      try {
        stream[method]("abcd", encoding);
        if (method !== "update") {
          if (method === "write") stream.end();
          console.log(name, method, stream.read().toString("hex"));
        } else console.log(name, method, stream.digest("hex"));
      } catch (error: any) {
        console.log(name, method, error.name, error.code, JSON.stringify(error.message));
      }
    }
  }
}
