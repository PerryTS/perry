// A WebSocket server made on first use and kept: every later call returns the
// same object. The constructor's result must never be taken for `undefined`.
import { WebSocketServer } from "ws";

let wss: any;
let made = 0;
function getServer(): any {
  if (!wss) {
    wss = new WebSocketServer({ noServer: true });
    made++;
  }
  return wss;
}
getServer();
getServer();
console.log("server", getServer() !== undefined, "made", made);

class Hub {
  private server: any = null;
  made = 0;
  open(): any {
    if (this.server === null) {
      this.server = new WebSocketServer({ noServer: true });
      this.made++;
    }
    return this.server;
  }
}
const hub = new Hub();
const first = hub.open();
console.log("hub", hub.open() === first, hub.open() !== null, hub.made);
process.exit(0);
