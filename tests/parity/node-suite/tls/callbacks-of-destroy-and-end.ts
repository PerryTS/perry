// Callbacks of destroy, end and write of a TLS client socket.
import fs from "node:fs"; import tls from "node:tls";
const key = fs.readFileSync(new URL("./fixtures/localhost-key.pem", import.meta.url));
const cert = fs.readFileSync(new URL("./fixtures/localhost-cert.pem", import.meta.url));
const wait = (n: number) => new Promise((r) => setTimeout(r, n)); let l: string[] = [];
const cb = (n: string) => (...a: any[]) => { l.push(n + " " + a.length + ":" + a.map((x) => x?.code ?? x?.message ?? String(x))); };
const s = tls.createServer({ key, cert }, (c) => { c.on("error", () => {}); c.resume(); }); await new Promise<void>((r) => s.listen(0, "127.0.0.1", r));
const T: Record<string, (c: any) => void> = {
  "destroy(null)": (c) => c.destroy(null, cb("cb")), "destroy(err)": (c) => c.destroy(new Error("x"), cb("cb")),
  "twice": (c) => { c.destroy(null, cb("1")); c.destroy(null, cb("2")); }, "end": (c) => c.end("x", cb("e")), "wae": (c) => { c.end(); c.write("x", cb("w")); }, "soon": (c) => { c.write("x", cb("w")); c.destroySoon(); } };
for (const [n, f] of Object.entries(T)) { const c = tls.connect({ port: (s.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false }); await new Promise((r) => c.once("secureConnect", r)); c.on("error", (e: any) => l.push("error " + (e.code ?? e.message))); c.on("close", () => l.push("close")); f(c); await wait(60); console.log(n, "|", l.join(" > ")); l = []; }
s.close();
