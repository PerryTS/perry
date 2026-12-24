import * as http from "node:http";

const req = new http.IncomingMessage(null as any);
const response = new http.ServerResponse(req);

function checkBirth(message: any) {
    console.log(Object.getPrototypeOf(message._events) === Object.prototype);
    console.log(Object.keys(message._events).join(","));
    console.log(Object.prototype.hasOwnProperty.call(message, "_eventsCount"), message._eventsCount);
    message.statusCode = 203;
    const listener = () => {};
    message.on("finish", listener);
    const keys = Object.keys(message);
    console.log(keys.indexOf("statusCode"), keys.indexOf("_eventsCount"), keys.length);
    console.log(message._eventsCount);
    message.removeListener("finish", listener);
    console.log(Object.keys(message._events).join(","), message._eventsCount);

    const first = () => {};
    const second = () => {};
    console.log(Object.hasOwn(message._events, "close"), message._events.close === undefined);
    message.on("close", first);
    console.log(message._events.close === first, message._eventsCount);
    message.on("close", second);
    const list = message._events.close;
    console.log(Array.isArray(list), list.length, list[0] === first, list[1] === second);
    message.removeListener("close", first);
    console.log(message._events.close === second, message._eventsCount);
    message.removeListener("close", second);
    console.log(Object.hasOwn(message._events, "close"), message._events.close === undefined, message._eventsCount);
}

checkBirth(req);
checkBirth(response);
