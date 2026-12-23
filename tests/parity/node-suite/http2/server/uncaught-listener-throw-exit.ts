import { spawnSync } from "node:child_process";
import http2 from "node:http2";

// With no `uncaughtException` listener a throw out of a listener, or the
// rejection of an async one, ends the process: exit code 1 and the error on
// stderr.
const mode = process.env.HTTP2_THROW_MODE;
if (mode === undefined) {
  const args = [...process.execArgv, ...process.argv.slice(1)];
  for (const mode of ["request", "stream", "session", "async"]) {
    const child = spawnSync(process.execPath, args, {
      env: { ...process.env, HTTP2_THROW_MODE: mode },
      encoding: "utf8",
    });
    console.log(mode, child.status, JSON.stringify(child.stdout), /Error: boom/.test(child.stderr));
  }
} else {
  const server = http2.createServer();
  const fail = () => {
    console.log("throws");
    throw new Error("boom");
  };
  server.on(mode === "async" ? "request" : mode, mode === "async" ? async () => fail() : fail);
  process.on("exit", (code) => console.log("exit", code));
  server.listen(0, "127.0.0.1", () => {
    const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
    client.on("error", () => {});
    client.request({ ":path": "/" }).on("error", () => {}).end();
    setTimeout(() => {
      console.log("still running");
      process.exit(9);
    }, 2000);
  });
}
