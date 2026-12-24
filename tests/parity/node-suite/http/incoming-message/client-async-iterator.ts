// A client's response is an async iterable.
import http from "node:http";
import { text } from "node:stream/consumers";

const server = http.createServer((q, r) => {
  if (q.url === "/slow") {
    let count = 0;
    const timer = setInterval(() => {
      r.write(`c${count}`);
      if (++count === 3) (clearInterval(timer), r.end());
    }, 15);
  } else if (q.url === "/cut") {
    r.setHeader("Content-Length", 100);
    r.write("part");
    setTimeout(() => q.socket.destroy(), 20);
  } else if (q.url === "/open") r.write("one");
  else r.end(q.url === "/empty" ? undefined : "hello");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const open = (path: string) =>
  new Promise<any[]>((done) => {
    const request = http.get({ port, host: "127.0.0.1", agent: false, path }, (r) => done([r, request]));
  });

for (const path of ["/", "/slow", "/empty"]) {
  const [response] = await open(path);
  const out: string[] = [];
  for await (const chunk of response) out.push(`${Buffer.isBuffer(chunk)} ${chunk}`);
  await wait(5);
  console.log(path, out.join(", "), response.destroyed, response.complete, response.readableEnded);
}
{
  const [response] = await open("/");
  response.setEncoding("utf8");
  for await (const chunk of response) console.log(typeof chunk, chunk);
}
{
  const [response] = await open("/");
  console.log("text", await text(response));
}
{
  const [response] = await open("/cut");
  try {
    for await (const chunk of response) console.log("cut", String(chunk));
  } catch (error: any) {
    console.log("cut", error.code, error.message);
  }
}
{
  const [response, request] = await open("/open");
  const events: string[] = [];
  for (const event of ["aborted", "close", "end", "error"])
    response.on(event, (error: any) => events.push(`response ${event} ${error?.code}`));
  for (const event of ["abort", "close", "error"])
    request.on(event, (error: any) => events.push(`request ${event} ${error?.code}`));
  for await (const chunk of response) {
    console.log("break", String(chunk));
    break;
  }
  console.log(response.destroyed);
  await wait(20);
  console.log(response.destroyed, request.destroyed, events.join(", "));
}
{
  const [response] = await open("/open");
  try {
    for await (const _ of response) throw new Error("mine");
  } catch (error: any) {
    console.log(error.message);
  }
}
{
  const [response] = await open("/open");
  const iterator = response[Symbol.asyncIterator]();
  const { value, done } = await iterator.next();
  console.log(String(value), done);
  const next = iterator.next();
  response.destroy();
  await next.catch((error: any) => console.log("destroyed", error.code));
}
{
  const [response] = await open("/");
  await new Promise((done) => response.resume().on("end", done));
  for await (const chunk of response) console.log("not reached", chunk);
  console.log("over");
}
{
  const [response] = await open("/slow");
  for await (const chunk of response.iterator({ destroyOnReturn: false })) {
    console.log(String(chunk), response.destroyed);
    break;
  }
  const rest: string[] = [];
  for await (const chunk of response) rest.push(String(chunk));
  console.log(rest.join(""));
}
server.closeAllConnections();
server.close();
