console.log(typeof ErrorEvent, ErrorEvent.name, ErrorEvent.length, Object.getPrototypeOf(ErrorEvent) === Event);
console.log(Object.getOwnPropertyNames(ErrorEvent.prototype).join(","));
for (const key of ["message", "filename", "lineno", "colno", "error"]) {
  const desc = Object.getOwnPropertyDescriptor(ErrorEvent.prototype, key)!;
  console.log(key, typeof desc.get, desc.set, desc.enumerable, desc.configurable, desc.get!.name);
}

const cause = new RangeError("boom");
const event = new ErrorEvent("error", { message: "m", filename: "f.js", lineno: 3, colno: 7, error: cause, cancelable: true });
console.log(event.type, event.message, event.filename, event.lineno, event.colno, event.error === cause, event.cancelable);
console.log(event instanceof ErrorEvent, event instanceof Event, Object.prototype.toString.call(event));

const empty = new ErrorEvent("x");
console.log(JSON.stringify(empty.message), JSON.stringify(empty.filename), empty.lineno, empty.colno, empty.error);

for (const n of [-1.5, 4294967297, NaN, "3", null]) {
  const e = new ErrorEvent("e", { lineno: n as any, colno: n as any });
  console.log("number", JSON.stringify(n), e.lineno, e.colno);
}
console.log("message", new ErrorEvent("e", { message: 5 as any }).message);

const order: string[] = [];
const init: any = {};
for (const key of ["message", "lineno", "filename", "error", "composed", "colno", "cancelable", "bubbles"]) {
  Object.defineProperty(init, key, { get: () => (order.push(key), undefined) });
}
new ErrorEvent("e", init);
console.log("member order", order.join(","));

for (const bad of [5, "x"]) {
  try {
    new ErrorEvent("e", bad as any);
  } catch (e: any) {
    console.log("options", e.name, e.code, e.message);
  }
}
console.log("null options", new ErrorEvent("e", null as any).message === "");
try {
  new ErrorEvent(Symbol("x") as any);
} catch (e: any) {
  console.log("symbol type", e.name, e.message);
}
try {
  new (ErrorEvent as any)();
} catch (e: any) {
  console.log("no args", e.name, e.message);
}
try {
  Object.getOwnPropertyDescriptor(ErrorEvent.prototype, "message")!.get!.call({});
} catch (e: any) {
  console.log("receiver", e.name, e.code);
}
