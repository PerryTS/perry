// Every argument is evaluated before the first Get. Node 26 reads the
// readable strategy of a TransformStream before the writable one.
function source() {
  console.log("source");
  return {
    get type() { console.log("type"); return undefined; },
    get start() { console.log("start"); return (c: any) => console.log("run", c.desiredSize); },
    get pull() { console.log("pull"); return undefined; },
    get cancel() { console.log("cancel"); return undefined; },
  };
}
function sink() {
  console.log("sink");
  return {
    get type() { console.log("type"); return undefined; },
    get start() { console.log("start"); return () => console.log("run"); },
    get write() { console.log("write"); return undefined; },
    get close() { console.log("close"); return undefined; },
    get abort() { console.log("abort"); return undefined; },
  };
}
function transformer() {
  console.log("transformer");
  return {
    get readableType() { console.log("readableType"); return undefined; },
    get writableType() { console.log("writableType"); return undefined; },
    get start() { console.log("start"); return (c: any) => console.log("run", c.desiredSize); },
    get transform() { console.log("transform"); return undefined; },
    get flush() { console.log("flush"); return undefined; },
    get cancel() { console.log("cancel"); return undefined; },
  };
}
function strategy(label: string, mark: number) {
  console.log("strategy", label);
  return {
    get size() { console.log(label, "size"); return undefined; },
    get highWaterMark() { console.log(label, "highWaterMark"); return mark; },
  };
}
class R extends ReadableStream {
  constructor() { super(source(), strategy("r", 3)); }
}
class W extends WritableStream {
  constructor() { super(sink(), strategy("w", 4)); }
}
class T extends TransformStream {
  constructor() { super(transformer(), strategy("w", 5), strategy("r", 6)); }
}

new ReadableStream(source(), strategy("r", 3));
new R();
new WritableStream(sink(), strategy("w", 4));
new W();
new TransformStream(transformer(), strategy("w", 5), strategy("r", 6));
new T();
