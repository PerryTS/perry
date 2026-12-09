import * as net from "node:net";
import * as http from "node:http";
const list = new net.BlockList();
list.addAddress("127.0.0.1");
const check = net.BlockList.prototype.check;
console.log("before", check.call(list, "127.0.0.1"), check.call(list, "127.0.0.2"));
Object.setPrototypeOf(list, http.Server.prototype);
const H: any = http;
const returned = H.Server.call(list);
console.log("server", returned === undefined, list instanceof http.Server);
console.log("after", check.call(list, "127.0.0.1"), check.call(list, "127.0.0.2"));
const server = list as unknown as http.Server;
const listeningServer = server.listen(0, "127.0.0.1", function () {
    const addr = server.address();
    console.log("bound", this === server, typeof addr === "object" && addr !== null && addr.port > 0);
    console.log("both", check.call(list, "127.0.0.1"), check.call(list, "127.0.0.2"));
    server.close(() => console.log("closed"));
});
console.log("listen returned receiver", listeningServer === server);
