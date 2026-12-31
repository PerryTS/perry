// `new` of a class of another module below a native parent runs its constructor and field initializers.
import * as kinds from "./fixtures/imported_native_parent/kinds.ts";
import { OfReadable, OfMember, OfWritable, OfDuplex, OfTransform, OfPassThrough, OfEmitter, OfAgent, OfSocket, OfAsyncResource, OfGzip, OfMap, OfArray, OfError, OfBytes, OfURL, OfWebStream } from "./fixtures/imported_native_parent/kinds.ts";
import Default, { Alias, Args, Base, Below, BelowField, Countdown, Counted, Expression, Implicit, ImplicitField, Options, Private, Replaced, Target, Upper } from "./fixtures/imported_native_parent/streams.ts";
import { Again, DefaultAgain, Far, FarImplicit } from "./fixtures/imported_native_parent/below.ts";

function show(name: string, make: () => any) {
  try { console.log(name, make()); } catch (e: any) { console.log(name, "threw", e.message); }
}
const own = (x: any) => x.f + " " + x.b;

show("Readable", () => own(new OfReadable("t")));
show("stream.Readable", () => own(new OfMember("t")));
show("Writable", () => own(new OfWritable("t")));
show("Duplex", () => own(new OfDuplex("t")));
show("Transform", () => own(new OfTransform("t")));
show("PassThrough", () => own(new OfPassThrough("t")));
show("EventEmitter", () => own(new OfEmitter("t")));
show("Agent", () => own(new OfAgent("t")));
show("Socket", () => own(new OfSocket("t")));
show("AsyncResource", () => own(new OfAsyncResource("t")));
show("Gzip", () => own(new OfGzip("t")));
show("Map", () => own(new OfMap("t")));
show("Array", () => own(new OfArray("t")));
show("Error", () => own(new OfError("t")));
show("Uint8Array", () => own(new OfBytes("t")));
show("URL", () => own(new OfURL("t")));
show("ReadableStream", () => own(new OfWebStream("t")));
show("namespace", () => own(new kinds.OfReadable("n")) + own(new kinds.OfDuplex("n")));

const order: number[] = [];
const arg = (n: number) => { order.push(n); return n; };
show("arguments", () => new Args(arg(1), arg(2), arg(3), arg(4)).got + " evaluated " + order.join());
show("default argument", () => new Args(1).got);
show("arguments.length", () => new (Counted as any)(1, 2, 3).n);
show("super options", () => { const o = new Options(3); return o.readableHighWaterMark + " " + o.readableObjectMode; });
show("private field", () => new Private(2).p);
show("new.target", () => { const x = new Target(); return x.seen + " " + x.same; });
show("returned object", () => (new Replaced() as any).replaced);
show("two levels", () => new Base("b").base + ", " + new Below("m").mid + ", " + new BelowField("f").mid);
show("three modules", () => new Far("t").far);
show("no constructor", () => new Implicit({ highWaterMark: 5 }).readableHighWaterMark);
show("only a field", () => { const x = new ImplicitField({ highWaterMark: 6 }); return x.readableHighWaterMark + " " + x.q; });
show("below no constructor", () => { const x = new FarImplicit({ highWaterMark: 9 }); return x.fi + " " + x.readableHighWaterMark; });
show("expression, default, alias", () => new Expression(4).z + " " + new Default(5).d + " " + new Alias("al").l);
show("re-exported", () => new Again("r").base + " " + new DefaultAgain(6).d);

class HereField extends Base { here = this.base + "."; }
class Here extends Base { here: string; constructor() { super("here"); this.here = this.base + "."; } }
class HereTarget extends Target {}
show("subclass here", () => new HereField("h").here + " " + new Here().here);
show("subclass new.target", () => { const x = new HereTarget(); return x.seen + " " + x.same; });

const read: any[] = [];
new Countdown(3).on("data", (d) => read.push(d)).on("end", () => {
  console.log("read", read.join());
  const upper = new Upper("-");
  upper.on("data", (d) => console.log("transformed", String(d)));
  upper.write("ab");
  upper.end("cd");
});
