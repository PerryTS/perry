// An interface is an EventEmitter: for `events.once`, in an `any` value, and
// with every method of it.
import { once } from "node:events";
import readline from "node:readline";
import { PassThrough } from "node:stream";

const input = new PassThrough();
const rl = readline.createInterface({ input });
const line = once(rl, "line");
input.write("first\n");
console.log("once line", await line);

rl.on("custom", (a: any, b: any) => console.log("custom", a, b));
rl.once("custom", () => console.log("one time"));
console.log("emit", rl.emit("custom", 1, { b: 2 }), rl.emit("custom", 2), rl.emit("nobody"));
console.log("names", rl.eventNames().includes("custom"), rl.listeners("custom").length, rl.rawListeners("custom").length);
console.log("max", rl.getMaxListeners(), rl.setMaxListeners(20) === rl, rl.getMaxListeners());
try {
  rl.emit("error", new Error("unheard"));
} catch (error: any) {
  console.log("error", error.message);
}

const untyped: any = { rl }.rl;
const methods = ["on", "addListener", "once", "prependListener", "prependOnceListener", "off", "removeListener", "removeAllListeners", "listenerCount", "listeners", "rawListeners", "eventNames", "emit", "setMaxListeners", "getMaxListeners", "close", "pause", "resume", "prompt", "setPrompt", "getPrompt", "question", "write"];
console.log("missing", methods.filter((name) => typeof untyped[name] !== "function"));
const order: string[] = [];
const kept = () => order.push("kept");
const dropped = () => order.push("dropped");
console.log("chain", untyped.on("order", kept).on("order", dropped) === untyped);
untyped.prependListener("order", () => order.push("before"));
untyped.prependOnceListener("order", () => order.push("before once"));
untyped.off("order", dropped);
console.log("count", untyped.listenerCount("order"), untyped.emit("order"), untyped.emit("order"), order);
untyped.removeAllListeners("order");
console.log("none", untyped.listenerCount("order"), untyped.emit("order"));
untyped.setPrompt("? ");
console.log("prompt", JSON.stringify(untyped.getPrompt()));

const lines: string[] = [];
untyped.on("line", (text: string) => lines.push(text));
const close = once(rl, "close");
input.end("second\nthird");
console.log("once close", await close, lines);

const typed = new PassThrough();
const iterated = readline.createInterface({ input: typed });
setTimeout(() => {
  console.log("emit line", iterated.emit("line", "by hand"));
  typed.end("typed\n");
}, 20);
for await (const text of iterated) console.log("iterated", text);
