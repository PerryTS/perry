// `process.getBuiltinModule` has the functions of a builtin whose name, without
// the `node:` prefix, comes from a constant, a list, a condition or a cast.
const load = (id: string): any => process.getBuiltinModule(id as any);

const name = "zlib";
console.log(load(name).gzipSync("text").subarray(0, 2).toString("hex"));
for (const id of ["crypto", "string_decoder"]) console.log(id, Object.keys(load(id)).length > 0);
console.log(load("crypto").createHash("md5").update("a").digest("hex"));
const chosen = process.argv.length > 99 ? "http" : "net";
console.log(typeof load(chosen).createServer().listen);
console.log(typeof process.getBuiltinModule("tls" as any).createServer({}).listen);
console.log(process.getBuiltinModule("sqlite" as any), process.getBuiltinModule("pg" as any));
