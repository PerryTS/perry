import net from "node:net";

// Data handed to the system before destroy() was written: its callback gets no
// error. What never left the socket reports the destroyed stream.
const text = (e: any) => (e == null ? String(e) : `${e.code} ${e.message}`);
const server = net.createServer((s) => {
  s.on("error", () => {});
  s.resume();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as net.AddressInfo).port;
const cases: [string, (c: net.Socket, note: (name: string) => (e?: any) => void) => void][] = [
  ["write, destroy", (c, note) => { c.write("a", note("write")); c.destroy(); }],
  ["write, destroy(error)", (c, note) => { c.write("a", note("write")); c.destroy(new Error("mine")); }],
  ["end(cb), destroy", (c, note) => { c.end(note("end")); c.destroy(); }],
  ["end(data, cb), destroy", (c, note) => { c.end("x", note("end")); c.destroy(); }],
  ["destroy, end(cb)", (c, note) => { c.destroy(); c.end(note("end")); }],
  ["destroy, end(data, cb)", (c, note) => { c.destroy(); c.end("x", note("end")); }],
  ["destroy, write", (c, note) => { c.destroy(); c.write("x", note("write")); }],
  ["cork, write, destroy", (c, note) => { c.cork(); c.write("a", note("write")); c.destroy(); }],
];
for (const [name, run] of cases) {
  const seen: string[] = [];
  const client = net.connect(port, "127.0.0.1");
  client.on("error", (e) => seen.push(`error ${text(e)}`));
  await new Promise<void>((done) => client.once("connect", () => setTimeout(done, 5)));
  const closed = new Promise<void>((done) => client.once("close", () => { seen.push("close"); done(); }));
  run(client, (label) => (e) => seen.push(`${label} ${text(e)}`));
  seen.push("sync");
  await closed;
  await new Promise((done) => setTimeout(done, 20));
  console.log(name, ":", seen.join(" | "));
}
server.close();
