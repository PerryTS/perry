import * as http from "node:http";

const proto = http.Server.prototype;
const inherited = proto.on;
const events: string[] = [];
const marker = {};
const invalidListener = {};
let receiver: any;
const header = {
    toLowerCase() {
        events.push("lowercase");
        return marker;
    },
};
const options = {
    get uniqueHeaders() {
        events.push("uniqueHeaders");
        return [header, "A", "a"];
    },
};

// Node passes the listener to this.on. An override may accept a value
// that the inherited EventEmitter method would reject.
Object.defineProperty(proto, "on", {
    configurable: true,
    value: function (this: any, event: string, listener: any) {
        events.push(event);
        if (event === "request") {
            receiver = this;
            console.log("listener", listener === invalidListener);
            return this;
        }
        return inherited.call(this, event, listener);
    },
});
try {
    const server = (http.createServer as any)(options, invalidListener);
    const key = Object.getOwnPropertySymbols(server).find(k => k.description === "kUniqueHeaders");
    const headers = server[key!];
    console.log("receiver", receiver === server);
    console.log("order", events.join(","));
    console.log("unique", headers.size, headers.has(marker), headers.has("a"));
} finally {
    Reflect.deleteProperty(proto, "on");
}

events.length = 0;
try {
    (http.createServer as any)(options, invalidListener);
} catch (error: any) {
    console.log("inherited", error.name, error.code, events.length);
}
