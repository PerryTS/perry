// `require` in a variable, an object, an argument and a list loads builtins
// with their functions.
const load = require;
const again = load;
const holder = { load: again };
const through = (loader) => loader("zlib");

const { gzipSync, gunzipSync } = through(require);
console.log(gunzipSync(gzipSync("text")).toString());
console.log(again("crypto").createHash("md5").update("a").digest("hex"));
console.log(typeof holder.load("http").createServer().listen);
const [net, path] = ["net", "path"].map((id) => load(id));
console.log(typeof net.createServer().listen, path.basename("a/b"));
const record = module;
const fromRecord = record.require.bind(record);
console.log(typeof fromRecord("tls").createServer({}).listen);
