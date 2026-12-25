import { spawnSync } from "node:child_process";
import { readFileSync, rmSync } from "node:fs";
import http from "node:http";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import tls from "node:tls";

// A failed accept of one connection leaves the server listening.
const target = process.env.ACCEPT_TARGET;
if (target !== undefined) {
  const where: any = /^\d+$/.test(target) ? { port: Number(target), host: "127.0.0.1" } : { path: target };
  setTimeout(() => process.exit(1), 10_000).unref();
  for (let i = 0; i < 30; i++) {
    const client = net.connect(where);
    client.on("error", () => {});
    client.on("connect", () => (where.port ? client.resetAndDestroy() : client.destroy()));
  }
} else {
  const pem = (name: string) => readFileSync(new URL(`../../tls/fixtures/${name}`, import.meta.url));
  const secure = { key: pem("localhost-key.pem"), cert: pem("localhost-cert.pem") };
  const quiet = (socket: net.Socket) => void socket.on("error", () => {}).resume();
  const servers: [string, () => net.Server, boolean][] = [
    ["net", () => net.createServer(quiet), true],
    ["http", () => http.createServer(), true],
    ["https", () => https.createServer(secure), true],
    ["http2", () => http2.createServer() as any, false],
    ["http2 secure", () => http2.createSecureServer(secure) as any, false],
    ["tls", () => tls.createServer(secure, quiet), false],
  ];

  const run = async (name: string, server: net.Server, path?: string) => {
    server.on("error", (error: NodeJS.ErrnoException) => console.log(name, "server error", error.code));
    server.on("close", () => console.log(name, "close"));
    await new Promise<void>((resolve) =>
      path ? server.listen(path, resolve) : server.listen(0, "127.0.0.1", resolve),
    );
    const where: any = path
      ? { path }
      : { port: (server.address() as net.AddressInfo).port, host: "127.0.0.1" };
    spawnSync(process.execPath, [...process.execArgv, ...process.argv.slice(1)], {
      env: { ...process.env, ACCEPT_TARGET: String(path ?? where.port) },
      timeout: 20_000,
      killSignal: "SIGKILL",
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    const last = net.connect(where);
    const outcome = await new Promise((resolve) => {
      last.on("connect", () => resolve("connected"));
      last.on("error", (error: NodeJS.ErrnoException) => resolve(error.code));
    });
    console.log(name, server.listening, outcome);
    last.destroy();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  };

  for (const [name, create, local] of servers) {
    await run(name, create());
    if (local && process.platform !== "win32") {
      const path = join(tmpdir(), `accept-${process.pid}.sock`);
      rmSync(path, { force: true });
      await run(`${name} path`, create(), path);
    }
  }
}
