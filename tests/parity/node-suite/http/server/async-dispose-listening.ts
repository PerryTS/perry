// `server[Symbol.asyncDispose]()` closes a listening server, through the
// `close` the server has at the call.
import http from "node:http";
import net from "node:net";
import util from "node:util";

for (const [name, Server] of [["http", http.Server], ["net", net.Server]] as [string, any][]) {
  const method = Object.getOwnPropertyDescriptor(Server.prototype, Symbol.asyncDispose)!;
  console.log(name, method.value.name, method.value.length, method.writable, method.enumerable, method.configurable);

  const server = new Server();
  await new Promise<void>((resolve) => server.listen(0, resolve));
  server.on("close", () => console.log(name, "close event"));
  console.log(name, "result", await server[Symbol.asyncDispose](), server.listening);

  const custom = new Server();
  await new Promise<void>((resolve) => custom.listen(0, resolve));
  const close = custom.close;
  custom.close = function (callback: any) {
    return close.call(this, () => callback(new Error("from close")));
  };
  await custom[Symbol.asyncDispose]().then(
    () => console.log(name, "resolved"),
    (error: Error) => console.log(name, "rejected", error.message),
  );
}

for (const receiver of [{ _handle: {}, listening: true }, { _handle: {}, listening: true, close: Object.assign((done: any) => done(), {
  [util.promisify.custom]: () => Promise.reject(new Error("custom")),
}) }]) {
  for (const Server of [http.Server, net.Server] as any[]) {
    await Server.prototype[Symbol.asyncDispose].call(receiver).then(
      () => console.log("resolved"),
      (error: any) => console.log("rejected", error.code ?? error.message),
    );
  }
}

{
  await using server = http.createServer();
  await new Promise<void>((resolve) => server.listen(0, resolve));
  console.log("using", server.listening);
  server.on("close", () => console.log("using closed"));
}
