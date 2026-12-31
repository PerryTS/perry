import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// What a file response sends, and what refuses one.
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
  "/file": (s) => {
    log("  s return", s.respondWithFile(text, { "x-a": "1" }));
    log("  s", s.headersSent, s.writableEnded);
  },
  "/file headers undefined": (s) => s.respondWithFile(text),
  "/file offset": (s) => s.respondWithFile(text, {}, { offset: 3 }),
  "/file length": (s) => s.respondWithFile(text, {}, { length: 4 }),
  "/file offset length": (s) => s.respondWithFile(text, {}, { offset: 3, length: 4 }),
  "/file length over": (s) => s.respondWithFile(text, {}, { offset: 8, length: 40 }),
  "/file length zero": (s) => s.respondWithFile(text, {}, { length: 0 }),
  "/file length negative": (s) => s.respondWithFile(text, {}, { length: -5 }),
  "/file empty": (s) => s.respondWithFile(path.join(dir, "empty")),
  "/file missing": (s) => s.respondWithFile(path.join(dir, "none")),
  "/file missing onError": (s) => s.respondWithFile(path.join(dir, "none"), {}, { onError(e: any) {
    log("  s onError", e.code, e.syscall, this === undefined, arguments.length);
    s.respond({ ":status": 404 });
    s.end("none");
  } }),
  "/file directory": (s) => s.respondWithFile(dir),
  "/file directory onError": (s) => s.respondWithFile(dir, {}, { onError(e: any) {
    log("  s onError", e.code, e.message);
    s.respond({ ":status": 404 });
    s.end();
  } }),
  "/file statCheck": (s) => s.respondWithFile(text, { ":status": 206 }, { statCheck(this: any, stat: any, headers: any, extra: any) {
    log("  s statCheck", this === s, stat.size, stat.isFile(), headers[":status"], typeof headers.date, extra, arguments.length);
    headers["x-size"] = stat.size;
  } }),
  "/file statCheck false": (s) => s.respondWithFile(text, {}, { statCheck() {
    s.respond({ ":status": 304 });
    return false;
  } }),
  "/file statCheck answers": (s) => s.respondWithFile(text, {}, { statCheck() {
    s.respond({ ":status": 201 });
    s.end("own");
  } }),
  "/file statCheck false only": (s) => {
    s.respondWithFile(text, {}, { statCheck() {
      return false;
    } });
    setTimeout(() => {
      log("  s", s.headersSent, s.destroyed);
      s.respond();
      s.end("late");
    }, 30);
  },
  "/file statCheck bad header": (s) => s.respondWithFile(text, {}, { statCheck(_: any, headers: any) {
    headers.connection = "x";
  } }),
  "/file trailers": (s) => {
    s.on("wantTrailers", () => {
      log("  s wantTrailers");
      s.sendTrailers({ "x-t": "1" });
    });
    s.respondWithFile(text, {}, { waitForTrailers: true });
  },
  "/file 204": (s) => {
    trap("  s", () => s.respondWithFile(text, { ":status": 204 }));
    s.respond();
    s.end();
  },
  "/file 304": (s) => {
    trap("  s", () => s.respondWithFile(text, { ":status": 304 }));
    s.respond();
    s.end();
  },
  "/file 100": (s) => {
    trap("  s", () => s.respondWithFile(text, { ":status": 100 }));
    s.respond();
    s.end();
  },
  "/file options": (s) => {
    for (const o of [{ offset: "1" }, { length: "1" }, { statCheck: 1 }, { offset: null }, 5, null, []]) trap("  s " + plain(o), () => s.respondWithFile(text, {}, o));
    trap("  s path", () => s.respondWithFile(5));
    s.destroyed || (s.respond(), s.end());
  },
  "/file after respond": (s) => {
    s.respond();
    trap("  s", () => s.respondWithFile(text));
    trap("  s", () => s.respondWithFD(1));
    s.end();
  },
  "/file respond after": (s) => {
    s.respondWithFile(text);
    s.respond({ ":status": 202 });
    s.end("own");
  },
  "/file big": (s) => s.respondWithFile(big),
  "/file big part": (s) => s.respondWithFile(big, {}, { offset: 70_001, length: 500_000 }),
};
const server = http2.createServer();
server.on("stream", (s: any, h: any) => {
  for (const event of ["finish", "end", "aborted", "close"]) s.on(event, () => {
    // The program answers these itself.
    if (!["/file respond after", "/file 204"].includes(h["x-case"])) log("  s " + event);
  });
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
await ask("/file 204", "HEAD");
client.close();
server.close();
fs.rmSync(dir, { recursive: true });
