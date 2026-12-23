import * as tls from "node:tls";
import { serverContexts } from "../fixtures/server-contexts.js";

await serverContexts((options: any, listener: any) =>
  tls.createServer(options, (socket) => {
    socket.on("error", () => {});
    socket.once("data", () => listener({ socket }, { end: (text: string) => socket.end(text) }));
  }));
