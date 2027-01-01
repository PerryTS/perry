// listen({ fd }) asks for the descriptor before a port or a path. One that is no
// listening socket is an 'error' event, and a value that is no descriptor throws.
import * as net from "node:net";

const attempt = (name: string, options: any) =>
  new Promise<void>((resolve) => {
    const server = net.createServer();
    server.on("error", (error: any) => {
      console.log(name, error.name, error.code, error.message, error.syscall, error.address);
      console.log(name, Object.keys(error).join());
      resolve();
    });
    server.on("listening", () => {
      console.log(name, "listening");
      server.close(() => resolve());
    });
    try {
      console.log(name, server.listen(options) === server, server.listening);
    } catch (error: any) {
      console.log(name, "threw", error.name, error.code);
      resolve();
    }
  });

await attempt("not open", { fd: 9999 });
await attempt("with a port", { fd: 9999, port: 0 });
await attempt("with a path", { fd: 9999, path: "x" });
await attempt("negative", { fd: -1 });
await attempt("text", { fd: "3" });
await attempt("null", { fd: null });
await attempt("no descriptor but a port", { fd: null, port: 0, host: "127.0.0.1" });
