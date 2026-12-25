// `import()` of a builtin that only a run-time string names gives the module
// namespace: with `default`, sorted export names, and the same object each time.
const load = (id: string): Promise<any> => import(["node", id].join(":"));
const loadModule = (process as any).getBuiltinModule;

for (const id of [
  "events", "stream", "path", "fs", "fs/promises", "os", "url", "http", "timers", "buffer", "assert",
  "readline", "string_decoder",
]) {
  const namespace = await load(id);
  console.log(
    id,
    typeof namespace,
    typeof namespace.default,
    namespace.default === loadModule(id),
    "default" in namespace,
    "__module__" in namespace,
    Object.prototype.toString.call(namespace),
    Object.getPrototypeOf(namespace),
    Object.isExtensible(namespace),
    (await load(id)) === namespace,
  );
}
for (const id of ["events", "path", "os", "timers", "readline", "string_decoder"]) {
  console.log(id, Object.keys(await load(id)).join());
  console.log(id, Object.keys(loadModule(id)).sort().join());
}
const constants = await load("constants");
for (const name of ["RSA_SSLV23_PADDING", "UV_FS_O_RANDOM", "UV_FS_O_SEQUENTIAL", "UV_FS_O_SHORT_LIVED", "UV_FS_O_TEMPORARY"]) {
  console.log(name, name in constants, typeof constants[name], name in constants.default);
}
const sys = await load("sys");
console.log("sys", "parseEnv" in sys, sys.parseEnv("A=1").A);

const { default: EventEmitter, once } = await load("events");
const emitter = new EventEmitter();
emitter.on("ready", (value: number) => console.log("ready", value));
emitter.emit("ready", 7);
console.log(once === EventEmitter.once);
const path = await load("path");
console.log(path.join("a", "b"), path.default.join("a", "b"), path.posix.sep);
const { Readable } = await load("stream");
for await (const chunk of Readable.from(["x", "y"])) console.log(chunk);
const { existsSync, promises } = await load("fs");
console.log(existsSync("/"), typeof promises.readFile, promises === (await load("fs/promises")).default);
const { StringDecoder } = await load("string_decoder");
console.log(new StringDecoder("utf8").write(Buffer.from("é")));
const readline = await load("readline");
console.log(typeof readline.createInterface, typeof readline.clearLine, typeof readline.promises.createInterface);
const { setTimeout: wait } = await load("timers");
await new Promise<void>((resolve) => wait(() => resolve(), 1));
console.log("done");
