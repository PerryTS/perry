import * as http from "node:http";

const calls: string[] = [];
const server = http.createServer(function (this: any, req: any, res: any) {
    calls.push("handler " + (this === server));
    res.end("ok");
});
server.prependListener("request", function (this: any) {
    calls.push("prepended " + (this === server));
});
server.on("request", function (this: any) {
    calls.push("later " + (this === server));
});

const original = server.emit;
let requestEmits = 0;
server.emit = function (this: any, event: any, ...args: any[]) {
    if (event === "request") requestEmits++;
    return original.call(this, event, ...args);
};

server.listen(0, "127.0.0.1", 32, function (this: any) {
    console.log("listening", this === server, arguments.length);
    http.get({ host: "127.0.0.1", port: (server.address() as any).port }, (res: any) => {
        res.on("data", () => {});
        res.on("end", () => {
            console.log(calls.join(","), requestEmits);
            server.close();
        });
    });
});
