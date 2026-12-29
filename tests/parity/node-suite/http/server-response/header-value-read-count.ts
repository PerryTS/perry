import http from "node:http";

// How often a header value that is an object is turned into text: once when it
// is checked and once for the head, which the wire and `_header` share.
const paths: Record<string, (res: any) => void> = {
  end: (res) => res.end("ok"),
  streamed(res) {
    res.write("o");
    res.end("k");
  },
  severalWrites(res) {
    res.write("a");
    res.write("b");
    res.write("c");
    res.end();
  },
};

const server = http.createServer((req, res: any) => {
  let reads = 0;
  res.setHeader("X-Plain", "a");
  res.setHeader("X-Read", { toString: () => `read ${++reads}` });
  paths[req.url!.slice(1)](res);
  console.log(req.url, reads, /^X-Read: .*$/m.exec(res._header)![0]);
});
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as any;
  for (const name of Object.keys(paths)) {
    await new Promise<void>((resolve, reject) => {
      http.get({ port, host: "127.0.0.1", path: `/${name}`, agent: false }, (res) => {
        console.log(res.headers["x-plain"], res.headers["x-read"]);
        res.resume().on("end", resolve);
      }).on("error", reject);
    });
  }
  server.close();
});
