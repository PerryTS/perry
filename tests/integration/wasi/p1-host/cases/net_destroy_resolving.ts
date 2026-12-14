// Destroying a connection while its name is still being resolved cancels it:
// the host never connects, and the descriptor number is free for the next
// connection. The program outlives the cancelled lookup's 300 ms delay and uses
// the replacement connection after it, so a late answer for the old lookup would
// land on the reused descriptor. The first socket's 'close' and the second's
// 'connect' can come in either order, as in Node, so the program reports at the
// first data that both have happened.
import * as net from "node:net";

const started = Date.now();
const port = Number(process.env.PEER_PORT);
const first = net.connect(port, "slow.test");
first.on("error", (error: any) => console.log("first error", error.code));
let firstClosed = false;
first.on("close", () => (firstClosed = true));
setTimeout(() => {
  first.destroy();
  let connected = false;
  const second = net.connect(port, "127.0.0.1", () => {
    connected = true;
    setTimeout(() => second.write("ping"), 400);
  });
  second.on("data", (chunk) => {
    console.log("first closed", firstClosed, "literal connected", connected);
    const late = Date.now() - started >= 350;
    console.log("got", String(chunk), late ? "after the lookup's deadline" : "too early");
    second.end();
  });
  second.on("error", (error: any) => console.log("literal error", error.code));
  second.on("close", () => console.log("literal closed"));
}, 50);
