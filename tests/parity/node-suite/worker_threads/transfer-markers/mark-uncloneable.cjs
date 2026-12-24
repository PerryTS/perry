const { markAsUncloneable, MessageChannel } = require("node:worker_threads");
const { port1, port2 } = new MessageChannel();
let reads = 0;
const obj = Object.freeze({ get field() { reads++; return 1; } });
console.log(markAsUncloneable(obj), markAsUncloneable(obj), markAsUncloneable(17));
try { structuredClone(obj); } catch (e) { console.log("clone", e.name, e.code); }
try { port1.postMessage({ obj }); } catch (e) { console.log("post", e.name, e.code); }
const proxy = new Proxy({}, {
  get() { reads++; },
  set() { reads++; return true; },
});
try { markAsUncloneable(proxy); } catch (e) { console.log("proxy", e.name, e.message); }
console.log("reads", reads);
port1.close();
port2.close();
