// close() inside a listener or a question: the other lines of the chunk still arrive, later chunks do not.
import * as rl from "node:readline";
import { PassThrough, Writable } from "node:stream";
const wait = (ms = 20) => new Promise((ok) => setTimeout(ok, ms));
const output: any = new Writable({ write: (_c, _e, cb) => cb() });
let input: any;
let events: string[];
const open = () => {
  input = new PassThrough();
  events = [];
  return { input, output, terminal: false };
};
const show = async (name: string) => {
  await wait();
  console.log(name + ":", events.join());
};
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.on("line", (l) => {
    events.push(l);
    if (l === "b") r.close();
  });
  input.write("a\nb\nc\nd\ntail");
  input.write("e\nf\n");
  input.end("g\n");
  await show("a line listener");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.once("close", () => events.push("close once"));
  r.once("line", (l) => events.push("once " + l));
  r.on("line", (l) => {
    events.push(l);
    r.close();
    r.close();
  });
  input.write("a\nb\nc\n");
  await show("a second close listener and a once listener");
}
{
  const r = rl.createInterface(open());
  r.once("close", () => events.push("close once"));
  r.on("line", (l) => (events.push(l), r.close()));
  input.write("a\nb\nc\n");
  await show("only a once close listener");
}
{
  const r = rl.createInterface(open());
  r.on("line", (l) => (events.push(l), r.close()));
  input.write("a\nb\nc\n");
  await show("no close listener");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.on("line", (l) => events.push(l));
  r.question("?", (a) => {
    events.push("answer " + a);
    r.close();
  });
  input.write("a\nb\nc\n");
  await show("a question");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.on("line", (l) => events.push(l));
  r.question("?", (a) => {
    events.push("answer " + a);
    r.question("?", (a) => events.push("second answer " + a));
    r.close();
  });
  input.write("a\nb\nc\n");
  await show("a question that asks again");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => (events.push("close"), r.removeAllListeners("line")));
  r.on("line", (l) => (events.push(l), r.close()));
  input.write("a\nb\nc\n");
  await show("a listener that the close listener takes out");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.on("line", (l) => {
    events.push(l);
    if (l === "a") r.write("x\ny\n");
    if (l === "x") r.close();
  });
  input.write("a\nb\n");
  await show("write() inside a listener");
}
{
  const r = rl.createInterface(open());
  r.on("close", () => events.push("close"));
  r.on("line", (l) => (events.push(l), r.close()));
  input.end("a\nb\nrest");
  await show("a chunk that has the end behind it");
}
{
  const r = rl.createInterface(open());
  r.on("line", (l) => {
    events.push(l);
    if (l === "b") r.close();
  });
  const iterated: string[] = [];
  const iteration = (async () => {
    for await (const l of r) iterated.push(l);
  })();
  input.write("a\nb\nc\n");
  await iteration;
  await show("async iterator " + iterated.join());
}
