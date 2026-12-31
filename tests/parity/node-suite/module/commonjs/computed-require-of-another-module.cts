// The `require` that loads a builtin and the name of it are in two files.
const { load } = require("./fixtures/computed-require.cjs");
const zlib = load("zlib");
console.log(zlib.gunzipSync(zlib.gzipSync("text")).toString());
console.log(load("crypto").createHash("md5").update("a").digest("hex"));
