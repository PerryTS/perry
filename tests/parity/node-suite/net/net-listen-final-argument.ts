import * as net from "node:net";
const server = net.createServer();
let former = 0;
let last = 0;
server.once("listening", () => setImmediate(() => {
    console.log("last undefined", former);
    server.close(() => {
        server.listen(0, "127.0.0.1", 32, () => {
            last++;
            console.log("direct fourth", last);
            server.close();
        });
    });
}));
(net.Server.prototype.listen as any).call(server, 0, "127.0.0.1", () => { former++; }, undefined);
