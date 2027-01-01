// @ts-nocheck
// A class keeps its parent when the program reaches it through `import()`: the
// namespace exists before the module runs, and must not make the class then.
const has = (value, ...names) => names.map((name) => typeof value[name]).join();
const parentOf = (C) => Object.getPrototypeOf(C.prototype) === Object.getPrototypeOf(C).prototype;

const first = report(import("./fixtures/import_class_parents/native.mjs"), (m) => {
  console.log("inside", m.fromInside);
  for (const name of [
    "NamedEmitter", "DefaultEmitter", "TwoLevels", "InConst", "default",
    "Read", "Write", "Two", "Change", "Pass",
  ]) {
    const value = new m[name]();
    let heard = 0;
    value.on("event", (x) => { heard += x; });
    value.emit("event", 3);
    console.log(name, has(value, "on", "own", "read", "write", "pipe"), heard, parentOf(m[name]));
  }
  const e = new m.CtorEmitter(1, 2);
  console.log("CtorEmitter", has(e, "on"), e.sum);
  const r = new m.CtorRead({ highWaterMark: 7, read() {} });
  console.log("CtorRead", has(r, "read", "push"), r.kept, r.readableHighWaterMark);
  console.log("Resource", has(new m.Resource(), "runInAsyncScope"), new m.Resource().runInAsyncScope((x) => x, null, 5));
  const store = new m.Store();
  console.log("Store", store.run(6, () => store.getStore()));
  console.log("HttpAgent", has(new m.HttpAgent(), "destroy", "on"));
  const agent = new m.CtorAgent({ maxSockets: 3 });
  console.log("CtorAgent", has(agent, "destroy", "on"), agent.maxSockets, agent.own);
  console.log("HttpServer", has(new m.HttpServer(), "listen", "on"), parentOf(m.HttpServer));
  console.log("NetServer", has(new m.NetServer(), "listen", "on"), parentOf(m.NetServer));
  console.log("Zip", has(new m.Zip(), "write", "on"));
});

function report(promise, then) {
  return promise.then(then).catch((error) => console.log("failed", error.message));
}

first.then(() => report(import("./fixtures/import_class_parents/builtin.mjs"), (m) => {
  console.log("MapChild", new m.MapChild([[1, 2]]).own(), "SetChild", new m.SetChild([1, 1]).size);
  const error = new m.ErrorChild("text");
  console.log("ErrorChild", error.message, error.name, error instanceof Error);
  console.log("RangeChild", new m.RangeChild("far").message, new m.RangeChild() instanceof RangeError);
  console.log("EventChild", new m.EventChild("click").type);
  const target = new m.TargetChild();
  target.addEventListener("click", (event) => console.log("TargetChild", event.type));
  target.dispatchEvent(new m.EventChild("click"));
  console.log("PromiseChild", has(m.PromiseChild.resolve(1), "then"), m.PromiseChild.resolve(1) instanceof m.PromiseChild);
  console.log("ArrayChild", m.ArrayChild.from([1, 2]).length, "BytesChild", new m.BytesChild([1, 2]).length);
  console.log("RegExpChild", new m.RegExpChild("a").test("cat"));
})).then(() => report(import("./fixtures/import_class_parents/program.mjs"), (m) => {
  console.log("inside", m.fromInside);
  console.log("Child", new m.Child().base(), m.Child.made(), new m.default().own(), m.default.made());
  const e = new m.EmitterChild("name");
  console.log("EmitterChild", has(e, "on"), e.name);
  console.log("Mixed", new m.Mixed().mixed(), new m.Mixed().base(), m.Mixed.made());
  console.log("MixedEmitter", new m.MixedEmitter("n").mixed(), new m.MixedEmitter("n").name, has(new m.MixedEmitter(), "on"));
})).then(() => report(import("./fixtures/import_class_parents/again.mjs"), (m) => {
  console.log("again", has(new m.Renamed(), "on"), new m.default().own(), new m.Child().base());
}));
