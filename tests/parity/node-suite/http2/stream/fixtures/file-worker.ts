import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { parentPort } from "node:worker_threads";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const file = path.join(dir, "big");
fs.writeFileSync(file, Buffer.alloc(1_000_000, 7));
const server = http2.createServer();
server.on("stream", (stream: any) => stream.respondWithFile(file));
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const sizes = await Promise.all(
    Array.from({ length: 8 }, () => {
      return new Promise<number>((resolve) => {
        let size = 0;
        const request = client.request();
        request.on("data", (data: Uint8Array) => (size += data.length));
        request.on("close", () => resolve(size));
      });
    }),
  );
  parentPort!.postMessage(sizes.join());
  client.close();
  server.close();
  fs.rmSync(dir, { recursive: true });
});
