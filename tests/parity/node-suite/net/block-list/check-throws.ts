// A check that throws lets nothing through.
import net from "node:net";
import { once } from "node:events";

const failing = {
  check() {
    throw new Error("no answer");
  },
};
const uncaught = () =>
  new Promise<string>((resolve) => process.once("uncaughtException", (error) => resolve(error.message)));
let accepted = 0;
const server: any = net.createServer(() => accepted++);
server.listen(0, "127.0.0.1");
await once(server, "listening");
const port = server.address().port;

const dialing: any = new net.Socket();
dialing.blockList = failing;
dialing.on("connect", () => console.log("connected"));
dialing.on("error", () => {});
let thrown = uncaught();
dialing.connect(port, "127.0.0.1");
console.log("client:", await thrown);
dialing.destroy();

server.blockList = failing;
thrown = uncaught();
const visitor = net.connect(port, "127.0.0.1");
visitor.on("error", () => {});
console.log("server:", await thrown, accepted);
visitor.destroy();
server.close();
