import { readSync } from "node:fs";
import * as http from "node:http";

const agent = new http.Agent({ keepAlive: true });
const port = Number(process.env.PEER_PORT);
function get() {
  const req = http.get({ host: "127.0.0.1", port, agent }, res => res.resume());
  req.on("socket", () => console.log("reused", req.reusedSocket));
}

let responses = 0;
agent.on("free", () => {
  if (++responses === 3) return agent.destroy();
  if (responses === 2) {
    // The peer sends FIN while the event loop cannot read it.
    console.log("idle");
    if (readSync(0, Buffer.alloc(1), 0, 1, null) !== 1) throw new Error("missing peer signal");
  }
  get();
});
get();
