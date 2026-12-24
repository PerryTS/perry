import * as http from "node:http";

const reads: string[] = [];
const options = Object.create({
    get IncomingMessage() {
        reads.push("IncomingMessage");
        return http.IncomingMessage;
    },
    get ServerResponse() {
        reads.push("ServerResponse");
        return http.ServerResponse;
    },
    get headersTimeout() {
        reads.push("headersTimeout");
        return 12_345;
    },
    get rejectNonStandardBodyWrites() {
        reads.push("rejectNonStandardBodyWrites");
        return true;
    },
    toJSON() {
        reads.push("toJSON");
        return {};
    },
});

const server = http.createServer(options);
console.log("option reads", reads.join(","));
console.log("option values", server.headersTimeout, server.rejectNonStandardBodyWrites);

const keys: string[] = [];
const observed = new Proxy({}, {
    get(target, key, receiver) {
        keys.push(String(key));
        return Reflect.get(target, key, receiver);
    },
});
http.createServer(observed);
console.log("all option reads", keys.join(","));

keys.length = 0;
http.createServer(() => {}, observed as any);
console.log("handler first", keys.length);
