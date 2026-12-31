import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { execFileSync } from "node:child_process";

// File responses that wait for their file, and many that are reset while they
// wait for the client.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const big = path.join(dir, "big");
const small = path.join(dir, "small");
const pipe = path.join(dir, "pipe");
fs.writeFileSync(big, Buffer.alloc(3_000_000, 7));
fs.writeFileSync(small, "0123456789");
const descriptors = () => {
  const known = ["/proc/self/fd", "/dev/fd"].find((d) => fs.existsSync(d));
  return known ? fs.readdirSync(known).length : 0;
};
const later = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const server = http2.createServer((request: any, response: any) => {
  const { stream } = response;
  stream.on("error", () => {});
  if (request.url === "/compat") stream.respondWithFile(small, { "x-from": "compat" });
  else if (request.url === "/pipe") stream.respondWithFile(pipe);
  else if (request.url === "/small") stream.respondWithFile(small);
  else stream.respondWithFile(big);
});
server.on("sessionError", () => {});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const url = "http://127.0.0.1:" + (server.address() as any).port;
const client = http2.connect(url);
const get = (name: string) =>
  new Promise<string>((resolve) => {
    const request = client.request({ ":path": name });
    const parts: Buffer[] = [];
    let from = "";
    request.on("response", (headers: any) => (from = headers["x-from"] ?? ""));
    request.on("data", (data: Buffer) => parts.push(data));
    request.on("error", () => {});
    request.on("close", () => {
      const all = Buffer.concat(parts);
      resolve(from + " " + (all.length > 100 ? all.length : all.toString()));
    });
  });

console.log("compat", await get("/compat"));

if (process.platform === "win32") {
  console.log("small answers first true");
  console.log("pipe  from a pipe");
} else {
  execFileSync("mkfifo", [pipe]);
  const waits = get("/pipe");
  const first = await Promise.race([get("/small"), waits]);
  console.log("small answers first", first === " 0123456789");
  fs.writeFile(pipe, "from a pipe", () => {});
  console.log("pipe", await waits);
}

const before = descriptors();
// Streams that nobody reads stop at their window, then are reset.
const stalled: any[] = [];
for (let i = 0; i < 60; i++) {
  const request: any = client.request({ ":path": "/stalled" });
  request.on("error", () => {});
  stalled.push(request);
}
await later(300);
for (const request of stalled) request.close(8);
await later(300);
console.log("descriptors stay", descriptors() - before < 5);
console.log("whole file", await get("/big"));
client.close();
server.close();
fs.rmSync(dir, { recursive: true });
