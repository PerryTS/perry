// A client request's 'error' that nobody listens for is an uncaught exception.
import http from "node:http";
import https from "node:https";
import net from "node:net";
import { spawnSync } from "node:child_process";

const marker = "__client_error_without_listener_child__";
const aborted = "aborted";
const refused = { host: "127.0.0.1", port: 1 };
if (process.argv.includes(marker)) {
  process.on("exit", (code) => console.log("exit", code));
  http.get(process.argv.includes(aborted) ? { ...refused, signal: AbortSignal.abort() } : refused);
} else {
  let seen: string[] = [];
  process.on("uncaughtException", (error: any, origin) => seen.push(`${error.message} ${error.code} ${origin}`));
  const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
  const report = async (name: string, start: () => void, ms = 60) => {
    start();
    await wait(ms);
    console.log(name, JSON.stringify(seen));
    seen = [];
  };
  const server = net.createServer((c) => {
    c.on("error", () => {});
    c.once("data", (head) => {
      const path = String(head).split(" ")[1];
      if (path === "/hang-up") c.destroy();
      if (path === "/slow") setTimeout(() => c.end("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"), 100);
      if (path === "/cut") { c.write("HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\npart"); setTimeout(() => c.destroy(), 20); }
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const to = (path: string, extra = {}) => ({ host: "127.0.0.1", port: (server.address() as net.AddressInfo).port, path, agent: false as const, ...extra });

  await report("get refused", () => http.get(refused));
  await report("get refused, response callback", () => http.get(refused, () => seen.push("response")));
  await report("post refused", () => { const r = http.request({ ...refused, method: "POST" }); r.write("abc"); r.end(); });
  await report("https refused", () => https.get(refused));
  await report("hang up", () => http.get(to("/hang-up")));
  await report("destroy", () => { const r = http.get(to("/none")); setTimeout(() => r.destroy(), 10); });
  await report("destroy in a timeout listener", () => { const r = http.get(to("/none", { timeout: 20 })); r.on("timeout", () => r.destroy()); }, 100);

  await report("a signal aborted before", () => http.get({ ...refused, signal: AbortSignal.abort() }));

  // These are heard, or are no error in Node.
  await report("a listener", () => http.get(refused).on("error", (e: any) => seen.push(`heard ${e.code}`)));
  await report("a once listener", () => http.get(refused).once("error", (e: any) => seen.push(`heard ${e.code}`)));
  await report("a removed listener", () => { const f = () => seen.push("removed"); http.get(refused).on("error", f).off("error", f); });
  await report("a signal", () => http.get({ ...refused, signal: new AbortController().signal }));
  await report("an aborted signal", () => { const a = new AbortController(); http.get(to("/none", { signal: a.signal })); setTimeout(() => a.abort(), 10); });
  await report("a timeout nobody listens for", () => http.get(to("/slow", { timeout: 20 }), (r) => r.resume()), 200);
  await report("a cut response", () => http.get(to("/cut"), (r) => r.resume()));
  server.close();

  const script = process.argv[1];
  const self = typeof script === "string" && script.endsWith(".ts") ? [script] : [];
  for (const [how, text] of [["refused", "ECONNREFUSED"], [aborted, "AbortError"]]) {
    const child = spawnSync(process.execPath, [...self, marker, how], { encoding: "utf8", timeout: 10000 });
    console.log("nobody listens at all", how, child.status, child.stdout.trim(), child.stderr.includes(text));
  }
}
