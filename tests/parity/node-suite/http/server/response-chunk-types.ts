import http from "node:http";

// `write()` and `end()` check the type of the chunk before they read it.
const chunks: any[] = [{}, [], 5, true, 0, "", null, undefined, new ArrayBuffer(2), new Date(0), new Map(), new Uint8Array([65]), new Uint16Array([0x4241]), Buffer.from("q")];
const server = http.createServer((request, response: any) => {
  const chunk = chunks[Number(request.url!.slice(1))];
  for (const method of ["write", "end"]) {
    try {
      response[method](chunk);
      console.log(" ", method, "ok");
    } catch (error: any) {
      console.log(" ", method, error.name, error.code, error.message);
    }
  }
  if (!response.writableEnded) response.end();
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
for (const index of chunks.keys()) {
  console.log(index);
  const response = await fetch(`http://127.0.0.1:${(server.address() as any).port}/${index}`);
  console.log("  answer", Buffer.from(await response.arrayBuffer()).toString("hex"));
}
server.close();
