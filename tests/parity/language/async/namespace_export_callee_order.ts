// A callee reached through an exported namespace is read before an argument that suspends.
import { star } from "./fixtures/live-namespace.ts";
import * as ns from "./fixtures/live-namespace.ts";
import * as live from "./fixtures/live-bindings.ts";
import { call, change, reset } from "./fixtures/live-bindings.ts";

const later = async () => (await null, change());
const show = (name: string, result: unknown) => {
  console.log(name, JSON.stringify(result));
  reset();
};

show("call", star.call(await later()));
show("receiver", star.box.m(await later()));
show("new", new star.Made(await later()));
show("value", [star.count, await later(), star.count]);
show("nested call", ns.star.call(await later()));
show("nested receiver", ns.star.box.m(await later()));
show("nested value", [ns.star.count, await later(), ns.star.count]);
show("sequence nested call", (0, ns.star.call)(await later()));
show("sequence namespace call", (0, live.call)(await later()));
show("sequence named call", (0, call)(await later()));
