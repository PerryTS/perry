import http from "node:http";

// A body that is still on its way when the request is destroyed was not sent,
// and its callbacks say so.
const server = http.createServer((request) => request.on("error", () => {}));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const { port } = server.address() as any;
for (const size of [8_000_000, 1]) {
  const request = http.request({ port, host: "127.0.0.1", method: "POST" });
  const seen: string[] = [];
  request.on("error", (e: any) => seen.push(`error ${e.code}`));
  request.write(Buffer.alloc(size), (e: any) => seen.push(`write ${e?.code}`));
  request.end("z", ((e: any) => seen.push(`end ${e?.code}`)) as any);
  await new Promise((done) => setTimeout(done, 100));
  request.destroy();
  await new Promise((done) => setTimeout(done, 50));
  console.log(size, seen.sort().join(" | "));
}
process.exit(0);
