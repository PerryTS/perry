// A worker whose every loop turn runs an immediate still answers its sockets
// and reads its messages: one turn runs the queued immediates once, then polls.
import net from "node:net";
import { Worker } from "node:worker_threads";

const watchdog = setTimeout(() => {
  console.log("STOPPED");
  process.exit(3);
}, 20000);

const worker = new Worker(
  new URL("../../../fixtures/programs/_helpers/busy_immediates_worker.ts", import.meta.url),
);
worker.on("error", (error: Error) => console.log("worker error", error.message));
const exited = new Promise<number>((resolve) => worker.on("exit", resolve));
const port = await new Promise<number>((resolve) => worker.once("message", resolve));

let echoed = 0;
for (let i = 0; i < 100; i++) {
  const answer = await new Promise<string>((resolve, reject) => {
    let got = "";
    const socket = net.connect(port, "127.0.0.1", () => socket.write(`message ${i}`));
    socket.on("data", (chunk) => (got += chunk));
    socket.on("error", reject);
    socket.on("close", () => resolve(got));
  });
  if (answer === `message ${i}`) echoed++;
}
console.log("echoed", echoed);
worker.postMessage("stop");
console.log("exit", await exited);
clearTimeout(watchdog);
