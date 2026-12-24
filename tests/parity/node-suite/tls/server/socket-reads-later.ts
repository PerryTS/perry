// What a client sends waits until the program reads from the accepted socket.
import * as fs from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));

type Log = (...parts: unknown[]) => void;
const count = (s: any, log: Log) => {
  let n = 0;
  s.on("data", (d: Buffer) => { n += d.length; });
  s.on("end", () => log("end", n));
};
const length = (d: Buffer | null) => d === null ? null : d.length;
const sized = (size: number, delay = 0) => (s: any, log: Log) => setTimeout(() => {
  const sizes: number[] = [];
  s.on("readable", () => { for (let d; (d = s.read(size)) !== null;) sizes.push(d.length); });
  s.on("end", () => log("end", sizes.join()));
}, delay);
const cases: [string, (socket: any, log: Log) => void, any?][] = [
  ["paused", (s, log) => {
    log(s.readableFlowing, s.isPaused(), s.pause() === s, s.readableFlowing, s.isPaused());
    setTimeout(() => { count(s, log); log(s.readableFlowing); log(s.resume() === s, s.readableFlowing); }, 40);
  }],
  ["no listener yet", (s, log) => setTimeout(() => { log(s.readableLength); count(s, log); }, 40)],
  ["resumed without a listener", (s, log) => { s.on("end", () => log("end")); s.resume(); }],
  ["large", (s, log) => { s.pause(); setTimeout(() => { count(s, log); s.resume(); }, 60); }, { size: 5_000_000 }],
  ["one chunk at a time", (s, log) => {
    let n = 0;
    s.on("data", (d: Buffer) => { n += d.length; s.pause(); setTimeout(() => s.resume(), 1); });
    s.on("end", () => log("end", n));
  }, { size: 1_000_000 }],
  ["read()", (s, log) => setTimeout(() => {
    s.on("end", () => log("end"));
    log(s.read(2)?.toString(), s.read()?.toString(), s.read());
  }, 40)],
  ["readable", (s, log) => {
    let text = "";
    s.on("readable", () => { for (let d; (d = s.read()) !== null;) text += d; });
    s.on("end", () => log("end", text));
  }],
  ["resume() with a 'readable' listener", (s, log) => {
    let text = "";
    s.on("readable", () => { for (let d; (d = s.read()) !== null;) text += d; });
    s.on("end", () => log("end", text));
    s.resume();
    log(s.readableFlowing);
  }],
  ["'readable' removed, 'data' stays", (s, log) => {
    const readable = () => log("unexpected readable");
    s.on("readable", readable);
    count(s, log);
    s.off("readable", readable);
  }],
  ["'readable' removed, 'data' later", (s, log) => {
    s.on("readable", () => log("unexpected readable"));
    s.removeAllListeners("readable");
    setTimeout(() => count(s, log), 40);
  }],
  ["'data' after once('readable')", (s, log) => s.once("readable", () => {
    log("readable", length(s.read(2)));
    count(s, log);
  })],
  ["read(size) above the mark", sized(2_000_000), { size: 4_000_000 }],
  ["read(size) above the mark, late", sized(150_000, 60), { size: 400_000 }],
  ["read(size) above all", sized(16)],
  ["read(size) and a rest", sized(16), { size: 40 }],
  ["one long message", (s, log) => {
    const head = s.read(4);
    log(head);
    let need = 0;
    s.on("readable", () => {
      if (!need) need = Number(s.read(6)?.toString() ?? 0);
      if (need) { const d = s.read(need); if (d) log("message", d.length); }
    });
    s.on("end", () => log("end"));
  }, { data: Buffer.from("200000" + "x".repeat(200_000)) }],
  ["read(size) while paused", (s, log) => {
    s.pause();
    s.on("end", () => log("end"));
    setTimeout(() => {
      log(length(s.read(0)), s.readableLength, length(s.read(-1)), length(s.read(9)), s.isPaused());
      log(length(s.read(3)), s.readableLength, length(s.read(9)));
    }, 60);
    // The client ended meanwhile.
    setTimeout(() => log(length(s.read(9)), length(s.read(9))), 200);
  }, { data: Buffer.from("hello"), open: 100 }],
  ["odd sizes", (s, log) => setTimeout(() => {
    log(length(s.read("2")), length(s.read(1.5)), length(s.read(null)), length(s.read(Infinity)));
    try { s.read(2 ** 31); } catch (e: any) { log(e.code, e.message); }
  }, 60)],
  ["'data' of a read()", (s, log) => {
    s.on("data", (d: Buffer) => log("data", d.length));
    s.pause();
    s.on("end", () => log("end"));
    setTimeout(() => log(length(s.read(2)), length(s.read()), length(s.read())), 60);
  }],
  ["held is bounded", (s, log) => {
    s.pause();
    setTimeout(() => {
      log(s.readableLength > 60_000, s.readableLength < 5_000_000);
      log(length(s.read(6_000_000)));
      setTimeout(() => { log(length(s.read(6_000_000))); s.destroy(); }, 200);
    }, 60);
  }, { size: 20_000_000 }],
  ["read after destroy", (s, log) => setTimeout(() => {
    s.destroy();
    log(length(s.read(2)), length(s.read()), length(s.read()));
    s.on("close", () => setTimeout(() => log(length(s.read())), 1));
  }, 60)],
  ["reset while held", (s, log) => {
    s.pause();
    s.on("end", () => log("end"));
    s.on("error", () => log("error", length(s.read(2))));
    s.on("close", () => { log(length(s.read()), length(s.read())); });
  }, { reset: true }],
  ["answer after a late read", (s, log) => setTimeout(() => { count(s, log); s.on("end", () => s.write("answer")); }, 40)],
  ["half open", (s, log) => setTimeout(() => {
    count(s, log);
    s.on("end", () => setTimeout(() => s.end("answer"), 20));
  }, 40), { allowHalfOpen: true }],
  ["destroyed while paused", (s, log) => { s.pause(); s.on("end", () => log("end")); setTimeout(() => s.destroy(), 40); }],
  ["destroyed in 'data'", (s, log) => s.on("data", (d: Buffer) => { log("data", d.length > 0); s.destroy(); })],
];

for (const [name, act, how = {}] of cases) {
  const lines: string[] = [];
  const log: Log = (...parts) => { lines.push(parts.map(String).join(" ")); };
  let accepted: Promise<void> | undefined;
  const server = tls.createServer({ key, cert, allowHalfOpen: how.allowHalfOpen }, (socket: any) => {
    socket.on("error", () => {});
    accepted = new Promise((done) => socket.on("close", () => done()));
    socket.on("close", () => log("close"));
    act(socket, log);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as any;
  // Between the two for the reset, which a socket under TLS cannot send.
  const relay = net.createServer((near) => {
    const far = net.connect(port, "127.0.0.1");
    near.on("error", () => {});
    far.on("error", () => {});
    near.pipe(far).pipe(near);
    setTimeout(() => far.resetAndDestroy(), 150);
  });
  if (how.reset) await once(relay.listen(0, "127.0.0.1"), "listening");
  const target = { host: "127.0.0.1", port: how.reset ? (relay.address() as any).port : port };
  const client: any = tls.connect({ ...target, rejectUnauthorized: false }, () => {
    client.write(how.data ?? (how.size ? Buffer.alloc(how.size, "x") : "hello"));
    if (!how.reset) setTimeout(() => client.end(), how.open ?? 0);
  });
  if (how.reset) setTimeout(() => client.destroy(), 300);
  let text = "";
  client.on("error", () => {});
  client.on("data", (d: Buffer) => { text += d; });
  await new Promise<void>((done) => client.on("close", () => done()));
  await accepted;
  server.close();
  await once(server, "close");
  if (how.reset) relay.close();
  await new Promise((done) => setTimeout(done, 10));
  console.log(`${name}:`, lines.join(" | "), "| client", text);
}
