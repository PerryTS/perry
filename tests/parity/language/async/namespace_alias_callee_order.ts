// A callee reached through an alias or an optional chain of a nested namespace is read before a suspending argument.
import * as ns from "./fixtures/live-namespace.ts";
import { change, reset } from "./fixtures/live-bindings.ts";

const later = async () => (await null, change());
const show = (name: string, result: unknown) => {
  console.log(name, JSON.stringify(result));
  reset();
};

show("optional call", ns.star?.call?.(await later()));
show("optional receiver", ns.star?.box?.m(await later()));
const star = ns.star;
show("alias call", star.call(await later()));
show("alias receiver", star.box.m(await later()));
const { box } = ns.star;
show("destructured receiver", box.m(await later()));
