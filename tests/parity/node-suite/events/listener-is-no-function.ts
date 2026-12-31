// Every listener slot takes a function or rejects its argument.
import http from "node:http";
import net from "node:net";
import readline from "node:readline";
import { PassThrough } from "node:stream";
import * as timers from "node:timers";
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = ['""', '"abcde"', '"abcdefgh"', "5", "5000000000", "1.1", "-2.5e-310", "true", "{}", "[1]"];
const request = http.get({ host: "127.0.0.1", port: 9 });
request.on("error", () => {});
const socket = new net.Socket();
const untyped: any = { request, socket, server: net.createServer(), timers };
const uses: Record<string, (v: any) => void> = {
  "process.on": (v) => { process.on("exit", v); },
  "process.once": (v) => { process.once("exit", v); },
  "process.addListener": (v) => { process.addListener("exit", v); },
  "process.prependListener": (v) => { process.prependListener("exit", v); },
  "socket.on": (v) => { socket.on("close", v); },
  "untyped socket.on": (v) => { untyped.socket.on("close", v); },
  "untyped socket.once": (v) => { untyped.socket.once("close", v); },
  "untyped server.on": (v) => { untyped.server.on("close", v); },
  "untyped server.once": (v) => { untyped.server.once("close", v); },
  "untyped setTimeout": (v) => { untyped.timers["set" + "Timeout"](v, 0); },
  "untyped setInterval": (v) => { untyped.timers["set" + "Interval"](v, 0); },
  "untyped setImmediate": (v) => { untyped.timers["set" + "Immediate"](v); },
};
for (const name of Object.keys(uses)) {
  for (const text of texts) {
    try {
      uses[name](parse(text));
      console.log(name, text, "taken");
    } catch (e: any) {
      console.log(name, text, e.name, e.code);
    }
  }
}
// Whether these throw is not asserted, only that the program goes on. An object
// is left out: a request keeps it and calls it.
const quiet: Record<string, (v: any) => void> = {
  "stdout.on": (v) => { process.stdout.on("drain", v); },
  "stdin.on": (v) => { process.stdin.on("data", v); },
  "request.on": (v) => { request.on("close", v); },
  "request.once": (v) => { request.once("close", v); },
  "untyped request.on": (v) => { untyped.request.on("close", v); },
  "untyped request.once": (v) => { untyped.request.once("close", v); },
  "readline.on": (v) => {
    const lines: readline.Interface = readline.createInterface({ input: new PassThrough() });
    try { lines.on("close", v); } finally { lines.close(); }
  },
  "net.createServer": (v) => { net.createServer({}, v); },
};
for (const name of Object.keys(quiet)) {
  for (const text of texts.slice(0, -2)) {
    try { quiet[name](parse(text)); } catch {}
  }
  console.log(name, "goes on");
}
request.destroy();
socket.destroy();
