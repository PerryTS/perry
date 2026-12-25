import https from "node:https";

const seen = { count: 1 };
const server: any = https.createServer();
server._setServerData({ ticketKeys: { valueOf() { seen.count = 2; return "ab".repeat(48); } } });
console.log("valueOf", seen.count, server.getTicketKeys()[0]);
