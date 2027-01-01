// Only a BlockList is a blockList; a falsy value is none.
import dgram from "node:dgram";
import http from "node:http";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";

const makers: Record<string, (value: any) => unknown> = {
  "net.createServer": (blockList) => net.createServer({ blockList } as any),
  "net.Socket": (blockList) => new net.Socket({ blockList } as any),
  "http.createServer": (blockList) => http.createServer({ blockList } as any),
  "https.createServer": (blockList) => https.createServer({ blockList } as any),
  "tls.createServer": (blockList) => tls.createServer({ blockList } as any),
  "http2.createServer": (blockList) => http2.createServer({ blockList } as any),
  "http2.createSecureServer": (blockList) => http2.createSecureServer({ blockList } as any),
  "dgram receive": (receiveBlockList) => dgram.createSocket({ type: "udp4", receiveBlockList } as any).close(),
  "dgram send": (sendBlockList) => dgram.createSocket({ type: "udp4", sendBlockList } as any).close(),
};
const look: any = { check: () => true };
for (const [name, make] of Object.entries(makers)) {
  for (const value of [1, "x", {}, [], look, null, 0, "", false, undefined, new net.BlockList()]) {
    try {
      make(value);
      console.log(name, "accepts", value instanceof net.BlockList ? "a BlockList" : JSON.stringify(value));
    } catch (error: any) {
      console.log(name, error.name, error.code, error.message);
    }
  }
}
for (const connect of [
  () => tls.connect({ port: 1, host: "127.0.0.1", blockList: {} } as any),
  () => net.connect({ port: 1, host: "127.0.0.1", blockList: {} } as any),
  () => http.get({ port: 1, host: "127.0.0.1", blockList: {} } as any),
  () => http2.connect("http://127.0.0.1:1", { blockList: {} } as any),
]) {
  try {
    connect().on("error", () => {});
    console.log("no error");
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
}
