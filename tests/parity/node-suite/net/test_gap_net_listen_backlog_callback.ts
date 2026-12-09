import * as net from "node:net";
const server = net.createServer();
let count = 0;
server.once("listening", () => {
    setImmediate(() => {
        console.log("fourth callback", count);
        server.close();
    });
});
const listen = net.Server.prototype.listen;
listen.call(server, 0, "127.0.0.1", 32, () => { count++; });
