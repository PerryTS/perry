import * as http from "node:http";
import * as https from "node:https";

const plain: any = new http.Agent();
const secure: any = new https.Agent();
console.log("http agent:", plain instanceof http.Agent, plain instanceof https.Agent);
console.log("https agent:", secure instanceof http.Agent, secure instanceof https.Agent);
console.log(
  "prototypes:",
  Object.getPrototypeOf(plain) === http.Agent.prototype,
  Object.getPrototypeOf(secure) === https.Agent.prototype,
);
console.log(
  "global agents:",
  http.globalAgent instanceof http.Agent,
  http.globalAgent instanceof https.Agent,
  https.globalAgent instanceof http.Agent,
);
console.log(
  "http agent has no session cache:",
  typeof plain._getSession,
  plain._sessionCache,
  plain.maxCachedSessions,
);
plain.destroy();
secure.destroy();
