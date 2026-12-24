import * as http from "node:http";
const server = http.createServer();
const marker = {tag: "override"};
function listenCallback(this: any, arg: any) {
  console.log("callback", this === marker, arg);
  if (this === server) server.close();
}
const saved = server.once;
server.once = function (event: any, cb: any) {
  console.log("registration", this === server, event, cb === listenCallback);
  cb.call(marker, 17);
  throw marker;
};
try {
  server.listen(0, "127.0.0.1", listenCallback);
} catch (error) {
  console.log("thrown", error === marker, server.address() === null);
}
server.once = saved;
