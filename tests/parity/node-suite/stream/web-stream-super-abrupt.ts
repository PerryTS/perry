// An absent highWaterMark gets the default. A throw ends conversion
// immediately, before the next getter, start call or derived field.
class R extends ReadableStream {
  constructor(obj: any, strategy: any) { super(obj, strategy); }
  done = console.log("initialized");
}
function source() {
  return {
    get type() { console.log("type"); return undefined; },
    get start() { console.log("start"); return (c: any) => console.log("run", c.desiredSize); },
    get pull() { console.log("pull"); return undefined; },
  };
}
function badStrategy() {
  return {
    get size() { console.log("size"); return undefined; },
    get highWaterMark(): number { console.log("throw"); throw "stop"; },
  };
}
new ReadableStream(source(), {});
new R(source(), {});
try { new ReadableStream(source(), badStrategy()); } catch (e) { console.log("caught", e); }
try { new R(source(), badStrategy()); } catch (e) { console.log("caught", e); }
