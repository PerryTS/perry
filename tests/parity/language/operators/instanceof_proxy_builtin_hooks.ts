// Constructors of builtin modules under a Proxy with a getPrototypeOf trap.
// Writable, Console and Channel have an @@hasInstance of their own in Node.
import { Console } from "node:console";
import dc from "node:diagnostics_channel";
import fs from "node:fs";
import { Duplex, PassThrough, Readable, Transform, Writable } from "node:stream";

const trapped = (target: any, trap: (target: any) => any): any => new Proxy(target, { getPrototypeOf: trap });
const real = (target: any) => Reflect.getPrototypeOf(target);
const none = () => null;
class MyDuplex extends Duplex {}
class MyWritable extends Writable {}
const streams: [string, any][] = [
  ["Duplex", new Duplex()], ["Transform", new Transform()], ["PassThrough", new PassThrough()],
  ["Writable", new Writable()], ["MyDuplex", new MyDuplex()], ["MyWritable", new MyWritable()],
  ["stdout", process.stdout], ["Readable", new Readable()], ["object", {}],
];
const dynamic: any = Writable;
for (const [name, stream] of streams) {
  const same = trapped(stream, real);
  const orphan = trapped(stream, none);
  console.log(name, same instanceof Writable, same instanceof dynamic, dynamic[Symbol.hasInstance](same),
    orphan instanceof Writable, trapped(new Proxy(stream, {}), none) instanceof Writable,
    same instanceof Duplex, orphan instanceof Duplex, orphan instanceof Readable,
    same instanceof MyWritable, same instanceof MyDuplex);
}

const own: any = new Console(process.stdout);
console.log(trapped(own, real) instanceof Console, trapped(own, none) instanceof Console,
  trapped(new Proxy(own, {}), none) instanceof Console, trapped({}, none) instanceof Console);

const Channel: any = (dc as any).Channel;
const channel: any = dc.channel("proxied");
console.log(trapped(channel, real) instanceof Channel, trapped(channel, none) instanceof Channel,
  trapped({}, () => Channel.prototype) instanceof Channel, trapped({}, real) instanceof Channel);
channel.subscribe(() => {});
console.log(trapped(channel, real) instanceof Channel, trapped(channel, none) instanceof Channel);

const stats: any = fs.statSync(".");
console.log(trapped(stats, real) instanceof fs.Stats, trapped(stats, none) instanceof fs.Stats);

// Console never asks the Proxy; Writable asks it first.
const ask = (check: () => any): string => { try { return String(check()); } catch (error: any) { return error.name; } };
const throws = () => { throw new RangeError("trap"); };
const primitive = () => 1;
for (const [name, C, instance] of [["Console", Console, own], ["Writable", Writable, streams[0][1]]] as [string, any, any][]) {
  const revoked = Proxy.revocable(instance, {});
  revoked.revoke();
  console.log(name, ask(() => revoked.proxy instanceof C));
  for (const target of [instance, {}]) {
    for (const trap of [throws, primitive, none, () => C.prototype, () => ({})]) {
      console.log(name, target === instance, ask(() => trapped(target, trap) instanceof C));
    }
  }
}
process.exit(0);
