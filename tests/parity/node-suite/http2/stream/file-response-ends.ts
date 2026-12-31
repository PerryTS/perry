import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// How a file response ends when the stream does not wait for it.
let shown = true;
const log = (...p: any[]) => {
  if (shown) console.log(...p);
};
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const big = path.join(dir, "big");
const N = 3_000_000;
fs.writeFileSync(big, Buffer.alloc(N, 97));
let fd = -1;
const cases: Record<string, (s: any, done: any) => void> = {
  "post read": (s) => {
    s.resume();
    s.respondWithFile(big);
  },
  "fd close code after": (s) => {
    fd = fs.openSync(big, "r");
    s.respondWithFD(fd);
    s.close(8);
  },
  "destroy after": (s) => {
    s.respondWithFile(big);
    s.destroy();
  },
  "destroy in onError": (s) => {
    s.respondWithFile(big + "x", {}, { onError(e: any) {
      log("  onError", e.code);
      s.destroy(e);
    } });
  },
  "close in statCheck": (s) => s.respondWithFile(big, {}, { statCheck() { s.close(8); } }),
  "fd writes only": (s) => {
    fd = fs.openSync(path.join(dir, "w"), "w");
    s.respondWithFD(fd);
  },
  "fd timers": (s) => {
    fd = fs.openSync(big, "r");
    s.respondWithFD(fd);
    setImmediate(() => log("  s", s.writableFinished, s.closed, s.destroyed));
  },
};
const server = http2.createServer();
server.on("stream", (s: any, h: any) => {
  for (const event of ["finish", "end", "aborted", "close"]) s.on(event, () => log("  s " + event, s.rstCode));
  s.on("error", (e: any) => log("  s error", e.code, e.message.replaceAll(dir, "DIR")));
  fd = -1;
  cases[h["x-case"]](s, 0);
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
await new Promise((r) => client.on("connect", r));
const descriptors = () => {
  const known = ["/proc/self/fd", "/dev/fd"].find((d) => fs.existsSync(d));
  return known ? fs.readdirSync(known).length : 0;
};
const round = async () => {
  for (const name of Object.keys(cases)) await new Promise<void>((resolve) => {
    log(name);
    const q: any = client.request({ ":method": name.startsWith("post") ? "POST" : "GET", "x-case": name });
    let size = 0;
    const own: any[] = [];
    const t = setTimeout(() => {
      log("  HANGS");
      resolve();
    }, 1500);
    if (name === "post read") q.end("x");
    q.on("response", (h: any) => own.push(["response", h[":status"], h["content-length"]]));
    q.on("data", (c: any) => {
      size += c.length;
      if (name === "client cancels" && size > 100_000) q.close(8);
    });
    q.on("error", (e: any) => own.push(["error", e.message]));
    q.on("close", () => setTimeout(() => {
      clearTimeout(t);
      for (const o of own) log("  c", ...o);
      log("  c close", size === N ? "all" : size < N ? (size ? "part" : 0) : size, q.rstCode);
      if (fd >= 0) {
        try {
          fs.closeSync(fd);
          log("  fd open");
        } catch {
          log("  fd shut");
        }
      }
      resolve();
    }, 60));
  });
};
await round();
const first = descriptors();
shown = false;
await round();
// Node loses one of the stream that `statCheck` closes.
console.log("descriptors lost", descriptors() - first > 1);
client.destroy();
server.close();
fs.rmSync(dir, { recursive: true });
