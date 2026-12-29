// Builtins that only a `getBuiltinModule` call names, without `node:`.
const load = (name: "net" | "zlib") => (name === "net" ? process.getBuiltinModule("net") : process.getBuiltinModule("zlib"));
const http = process.getBuiltinModule("http");
const { getBuiltinModule } = process;
const { StringDecoder } = getBuiltinModule("string_decoder");

console.log(String(load("zlib").inflateSync(load("zlib").deflateSync("text"))));
console.log(new StringDecoder("utf8").write(Buffer.from("text")));
const { AsyncLocalStorage } = process.getBuiltinModule("async_hooks");
console.log(new AsyncLocalStorage().run(1, () => 2));
const plain = load("net").createServer((socket: any) => socket.end("hello"));
plain.listen(0, "127.0.0.1", () => {
  load("net").connect((plain.address() as any).port, "127.0.0.1").on("data", (data: any) => {
    console.log(String(data));
    plain.close();
    const server = http.createServer((_request: any, response: any) => response.end("ok"));
    server.listen(0, "127.0.0.1", () => {
      http.get({ port: (server.address() as any).port, host: "127.0.0.1", agent: false }, (response: any) => {
        response.on("data", (body: any) => console.log(response.statusCode, String(body)));
        response.on("end", () => server.close(() => console.log("closed")));
      });
    });
  });
});
