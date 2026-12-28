import { spawn } from "node:child_process";
import net from "node:net";

// While the program is busy the server ends the idle connection. The next
// fetch goes out on another one, although no poll has read the end yet.
if (process.env.REUSE_SERVER) {
  setTimeout(() => process.exit(1), 20_000).unref();
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    socket.on("data", () => {
      socket.write("HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: keep-alive\r\n\r\nok");
      setTimeout(() => socket.end(), 5);
    });
  });
  server.listen(0, "127.0.0.1", () => console.log((server.address() as any).port));
} else {
  const child = spawn(process.execPath, process.argv.slice(1), {
    env: { ...process.env, REUSE_SERVER: "1" },
    stdio: ["ignore", "pipe", "ignore"],
  });
  const port = await new Promise((done) => child.stdout.once("data", (data) => done(String(data).trim())));
  let answered = 0;
  for (let i = 0; i < 10; i++) {
    try {
      answered += (await (await fetch(`http://127.0.0.1:${port}/`)).text()) === "ok" ? 1 : 0;
    } catch (e: any) {
      console.log(e.cause?.code);
    }
    await new Promise((done) => setTimeout(done, 1));
    const busy = performance.now() + 40;
    while (performance.now() < busy);
  }
  console.log("answered", answered);
  child.kill();
}
