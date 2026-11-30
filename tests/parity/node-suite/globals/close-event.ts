console.log(typeof CloseEvent, CloseEvent.name, CloseEvent.length, Object.getPrototypeOf(CloseEvent) === Event);
console.log(Object.getOwnPropertyNames(CloseEvent.prototype).join(","));
for (const key of ["wasClean", "code", "reason"]) {
  const desc = Object.getOwnPropertyDescriptor(CloseEvent.prototype, key)!;
  console.log(key, typeof desc.get, desc.set, desc.enumerable, desc.configurable, desc.get!.name);
}

const event = new CloseEvent("close", { code: 4000, reason: "bye", wasClean: true, bubbles: true });
console.log(event.type, event.code, event.reason, event.wasClean, event.bubbles, event.isTrusted);
console.log(event instanceof CloseEvent, event instanceof Event, Object.prototype.toString.call(event));

const empty = new CloseEvent("x");
console.log(empty.code, JSON.stringify(empty.reason), empty.wasClean, empty.bubbles);

for (const code of [-1, 1.9, "12", "abc", 70000, NaN, null]) {
  console.log("code", JSON.stringify(code), new CloseEvent("c", { code: code as any }).code);
}
console.log("reason", new CloseEvent("c", { reason: 5 as any }).reason);
console.log("bigint code", new CloseEvent("c", { code: 1000n as any }).code);
const lone = new CloseEvent("c", { reason: "\uD800x" }).reason;
console.log("lone surrogate", lone.length, lone.charCodeAt(0).toString(16));
const order: string[] = [];
const init: any = {};
for (const key of ["wasClean", "reason", "composed", "code", "cancelable", "bubbles"]) {
  Object.defineProperty(init, key, { get: () => (order.push(key), undefined) });
}
new CloseEvent("c", init);
console.log("member order", order.join(","));
try {
  new CloseEvent("c", { reason: Symbol("r") as any });
} catch (e: any) {
  console.log("symbol reason", e.name, e.message);
}
try {
  new CloseEvent(Symbol("x") as any);
} catch (e: any) {
  console.log("symbol type", e.name, e.message);
}

for (const init of [5, "x"]) {
  try {
    new CloseEvent("c", init as any);
  } catch (e: any) {
    console.log("init", e.name, e.message);
  }
}
try {
  new (CloseEvent as any)();
} catch (e: any) {
  console.log("no type", e.name, e.message);
}
try {
  Object.getOwnPropertyDescriptor(CloseEvent.prototype, "code")!.get!.call({});
} catch (e: any) {
  console.log("receiver", e.name, e.message);
}

const target = new EventTarget();
target.addEventListener("close", (e: any) => console.log("dispatched", e.code, e.reason, e.target === target));
target.dispatchEvent(new CloseEvent("close", { code: 1000, reason: "done" }));
