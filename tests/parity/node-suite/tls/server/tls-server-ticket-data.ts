import tls from "node:tls";
import https from "node:https";

function check(server: any) {
  const keys = server.getTicketKeys();
  console.log("initial", Buffer.isBuffer(keys), keys.length);
  const bytes = Buffer.alloc(48, 171);
  console.log("set", server.setTicketKeys(bytes) === undefined);
  bytes[0] = 0;
  const copy = server.getTicketKeys();
  console.log("copied", copy[0], copy.length);
  copy[0] = 1;
  const data = server._getServerData();
  console.log(Object.keys(data).join(","), data.ticketKeys === "ab".repeat(48));
  server.setTicketKeys(Buffer.alloc(48, 0));
  console.log("restore", server._setServerData(data) === undefined, server.getTicketKeys()[0]);
  try {
    server.setTicketKeys(Buffer.alloc(47));
    console.log("accepted short keys");
  } catch (e: any) {
    console.log("short", e.name, e.code);
  }
  console.log("unchanged", server.getTicketKeys()[0]);
}
check(tls.createServer());
check(https.createServer());
