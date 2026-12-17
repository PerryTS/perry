import { EventEmitter, errorMonitor, captureRejectionSymbol } from "node:events";
const ee = new EventEmitter({captureRejections: true});
function listen(a, b, tail) { console.log("listen", arguments.length, a, b, tail, this === ee); }
ee.on("newListener", function(type, fn) { console.log("new", arguments.length, typeof type, typeof fn); });
ee.on("removeListener", function(type, fn) { console.log("remove", arguments.length, type, typeof fn); });
ee.once("data", listen);
ee.prependListener("data", listen);
ee.emit("data", 1, 2);
ee.removeListener("data", listen);
ee.on(errorMonitor, function(e, v) { console.log("monitor", arguments.length, e, v); });
ee.on("error", listen);
ee.emit("error", 3, 4);
ee[captureRejectionSymbol] = function(e, event, ...xs) {
    console.log("hook", arguments.length, e, event, xs[0]);
};
ee.on("job", () => Promise.reject(5));
ee.emit("job", 6);
const fallback = new EventEmitter({captureRejections:true});
fallback.on("error", function(e) { console.log("rejection", arguments.length, e); });
fallback.on("job", () => Promise.reject(7));
fallback.emit("job", 8);
process.once("custom", function(a, b) { console.log("program", arguments.length, a, b); });
process.emit("custom", 9, 10);
process.once("exit", function(code) { console.log("host", arguments.length, code); });
