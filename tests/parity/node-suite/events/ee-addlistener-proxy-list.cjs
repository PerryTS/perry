// node's _addListener on a listener list that is a Proxy: the kEmitting read
// goes through the get trap, an emitting list (kEmitting > 0) is cloned and
// stored through the event map's setter, any other list grows through its own
// push. An event map with an accessor key is read once, never copied into.
const { EventEmitter } = require("node:events");

for (const active of [0, 1]) {
  const seen = { firstIndex: false, originalPush: false, copiedStore: false, readWarned: false, unrelatedEvent: false, keys: [] };
  const listener = () => {};
  const list = new Proxy({
    get 0() { seen.firstIndex = true; return listener; },
    1: listener,
    length: 2,
    push(cb) { seen.originalPush = true; },
    get warned() { seen.readWarned = true; return false; }
  }, {
    get(target, key, receiver) {
      seen.keys.push(typeof key === "symbol" ? key.toString() : key);
      if (typeof key === "symbol") return active;
      return Reflect.get(target, key, receiver);
    }
  });
  let stored;
  const map = {
    get otherEvent() { seen.unrelatedEvent = true; },
    get socket() { return list; },
    set socket(value) { seen.copiedStore = true; stored = value; }
  };
  const self = { _events: map, _maxListeners: 0 };
  const ret = EventEmitter.prototype.on.call(self, "socket", listener);
  console.log(active, JSON.stringify([seen.firstIndex, seen.originalPush, seen.copiedStore, seen.readWarned, seen.unrelatedEvent]), seen.keys.join(","));
  console.log("returns target:", ret === self);
  if (stored !== undefined) {
    console.log("copy:", Array.isArray(stored), stored.length, stored[0] === listener, stored[2] === listener, String(stored[Object.getOwnPropertySymbols(stored)[0]]), stored.warned === undefined);
  }
}

// The kEmitting value is compared with `> 0`: an object runs its valueOf.
{
  const seen = { compared: false, keys: [] };
  const listener = () => {};
  const list = new Proxy({ 0: listener, length: 1, push(cb) {} }, {
    get(target, key, receiver) {
      seen.keys.push(typeof key === "symbol" ? key.toString() : key);
      if (typeof key === "symbol") return { valueOf() { seen.compared = true; return 0; } };
      return Reflect.get(target, key, receiver);
    }
  });
  EventEmitter.prototype.on.call({ _events: { socket: list }, _maxListeners: 0 }, "socket", listener);
  console.log(seen.compared, seen.keys.join(","));
}

// prependListener on a Proxy list calls its unshift; a Proxy over an Array
// grows the target through Array.prototype.push and its traps.
{
  const calls = [];
  const a = () => {}, b = () => {};
  const list = new Proxy({ length: 1, 0: a, unshift(cb) { calls.push("unshift:" + (cb === b)); } }, {
    get(target, key, receiver) {
      if (typeof key !== "symbol") calls.push("get:" + key);
      return Reflect.get(target, key, receiver);
    }
  });
  EventEmitter.prototype.prependListener.call({ _events: { x: list }, _maxListeners: 0 }, "x", b);
  console.log(calls.join(","));

  const traps = [];
  const arr = [a, a];
  const px = new Proxy(arr, {
    get(target, key, receiver) { if (typeof key !== "symbol") traps.push("get:" + key); return Reflect.get(target, key, receiver); },
    set(target, key, value, receiver) { traps.push("set:" + String(key)); return Reflect.set(target, key, value, receiver); }
  });
  const e = new EventEmitter();
  e._events.y = px;
  e.on("y", b);
  console.log(traps.join(","), arr.length, arr[2] === b, e._events.y === px);
}
