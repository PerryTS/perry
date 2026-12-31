import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// What a response from a descriptor sends; the descriptor stays the program's.
const log = (...p: any[]) => console.log(...p);
const plain = (o: any) => JSON.stringify(o);
const trap = (name: string, run: () => any) => {
  try {
    log(name, run());
  } catch (e: any) {
    log(name, e.name, e.code, e.message);
  }
};
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const text = path.join(dir, "f.txt");
const big = path.join(dir, "big");
fs.writeFileSync(text, "0123456789");
const bytes = Buffer.alloc(1_000_003);
for (let i = 0; i < bytes.length; i++) bytes[i] = i * 7 + (i >> 8);
fs.writeFileSync(big, bytes);
fs.writeFileSync(path.join(dir, "empty"), "");
let fd = -1;
const cases: Record<string, (s: any) => void> = {
  "/fd": (s) => {
    fd = fs.openSync(text, "r");
    log("  s return", s.respondWithFD(fd, { "x-a": "1" }));
    log("  s", s.headersSent, s.writableEnded);
    trap("  s again", () => s.respond());
  },
  "/fd offset length": (s) => {
    fd = fs.openSync(text, "r");
    s.respondWithFD(fd, {}, { offset: 2, length: 3 });
  },
  "/fd length over": (s) => {
    fd = fs.openSync(text, "r");
    s.respondWithFD(fd, {}, { offset: 2, length: 30 });
  },
  "/fd position": (s) => {
    fd = fs.openSync(text, "r");
    fs.readSync(fd, Buffer.alloc(4));
    s.respondWithFD(fd);
  },
  "/fd statCheck": (s) => {
    fd = fs.openSync(text, "r");
    s.respondWithFD(fd, {}, { statCheck(this: any, stat: any, headers: any, extra: any) {
      log("  s statCheck", this === s, stat.size, plain(extra), arguments.length);
      extra.offset = 1;
      extra.length = 2;
      headers["x-size"] = stat.size;
    } });
  },
  "/fd statCheck false": (s) => {
    fd = fs.openSync(text, "r");
    s.respondWithFD(fd, {}, { statCheck() {
      s.respond({ ":status": 304 });
      return false;
    } });
  },
  "/fd trailers": (s) => {
    fd = fs.openSync(text, "r");
    s.on("wantTrailers", () => {
      log("  s wantTrailers");
      s.sendTrailers({ "x-t": "1" });
    });
    s.respondWithFD(fd, {}, { waitForTrailers: true });
  },
  "/fd closed": (s) => {
    const f = fs.openSync(text, "r");
    fs.closeSync(f);
    fd = -1;
    s.respondWithFD(f);
  },
  "/fd closed statCheck": (s) => {
    const f = fs.openSync(text, "r");
    fs.closeSync(f);
    fd = -1;
    s.respondWithFD(f, {}, { statCheck() {} });
  },
  "/fd FileHandle": async (s) => {
    const file = await fs.promises.open(text, "r");
    s.on("close", async () => {
      log("  s handle open", file.fd >= 0);
      await file.close();
    });
    s.respondWithFD(file, {}, { length: 2 });
  },
  "/fd bad": (s) => {
    for (const v of ["1", null, undefined, {}, true]) trap("  s " + String(v), () => s.respondWithFD(v));
    s.respond();
    s.end();
  },
};
const server = http2.createServer();
server.on("stream", (s: any, h: any) => {
  for (const event of ["finish", "end", "aborted", "close"]) s.on(event, () => log("  s " + event));
  s.on("error", (e: any) => log("  s error", e.code, e.message.replaceAll(dir, "DIR")));
  fd = -1;
  cases[h["x-case"]](s);
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
await new Promise((r) => client.on("connect", r));
const ask = (name: string, method: string) => new Promise<void>((resolve) => {
  log(name, method);
  const limit = setTimeout(() => {
    log("  HANGS");
    resolve();
  }, 2000);
  const q: any = client.request({ ":method": method, "x-case": name });
  const own: any[] = [];
  const got: Buffer[] = [];
  q.on("response", (h: any, f: number) => {
    delete h.date;
    own.push(["response", plain(h), f]);
  });
  q.on("trailers", (h: any) => own.push(["trailers", plain(h)]));
  q.on("data", (c: any) => got.push(c));
  q.on("error", (e: any) => own.push(["error", e.code, e.message]));
  q.on("close", () => setTimeout(() => {
    for (const o of own) log("  c", ...o);
    const all = Buffer.concat(got);
    log("  c", all.length > 100 ? all.length + " " + (all.equals(bytes) || all.equals(bytes.subarray(70_001, 570_001))) : all.toString(), q.rstCode);
    if (fd >= 0) {
      let open = true;
      try {
        fs.fstatSync(fd);
        fs.closeSync(fd);
      } catch {
        open = false;
      }
      log("  fd open", open);
    }
    clearTimeout(limit);
    resolve();
  }, 60));
});
for (const name of Object.keys(cases)) await ask(name, "GET");
client.close();
server.close();
fs.rmSync(dir, { recursive: true });
