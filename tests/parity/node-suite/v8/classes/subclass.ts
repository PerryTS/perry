// A class can extend each codec class of node:v8, and each of them can be
// constructed through an alias or Reflect.construct.
import v8 from "node:v8";
import { DefaultDeserializer, DefaultSerializer, Serializer } from "node:v8";

const run = (name: string, body: () => unknown) => {
  try {
    console.log(name + ":", body());
  } catch (error: any) {
    console.log(name + ":", error.name, error.code ?? error.message);
  }
};
const written = (codec: any, value: unknown) => {
  codec.writeHeader();
  codec.writeValue(value);
  return v8.deserialize(codec.releaseBuffer());
};
const read = (codec: any) => {
  codec.readHeader();
  return codec.readValue();
};

run("serializer", () => {
  class S extends v8.Serializer { extra = 1; }
  const s = new S();
  return [s instanceof S, s instanceof v8.Serializer, s.extra, written(s, { a: 2 }).a].join();
});
run("deserializer", () => {
  class D extends v8.Deserializer {}
  return read(new D(v8.serialize([1, 2]))).join();
});
run("default serializer", () => {
  class S extends DefaultSerializer {
    calls = 0;
    writeValue(value: any) { this.calls++; return super.writeValue(value); }
  }
  const s = new S();
  return [written(s, "x"), s.calls, s instanceof v8.Serializer].join();
});
run("default deserializer", () => {
  class D extends DefaultDeserializer {
    constructor(...args: [any]) { super(...args); }
  }
  return read(new D(v8.serialize("y")));
});
run("own constructor", () => {
  class S extends Serializer {
    z: number;
    constructor(z: number) { super(); this.z = z; }
  }
  const s = new S(3);
  return [written(s, [s.z]).join(), Object.keys(s).join(), JSON.stringify(s), s.constructor.name].join(" ");
});
run("two levels", () => {
  class A extends v8.Serializer {}
  class B extends A { q = 1; }
  const b = new B();
  b.writeHeader();
  b.writeDouble(1.5);
  return [b.releaseBuffer().length, b.q].join();
});
run("separate states", () => {
  class S extends v8.Serializer {}
  const all = Array.from({ length: 200 }, () => new S());
  all.forEach((s, i) => { s.writeHeader(); s.writeValue({ i, text: "t".repeat(i) }); });
  return all.every((s, i) => { const v: any = v8.deserialize(s.releaseBuffer()); return v.i === i && v.text.length === i; });
});

const Alias = v8.Serializer;
run("alias", () => written(new Alias(), 4));
run("alias subclass", () => { class S extends Alias {} return written(new S(), 5); });
run("Reflect.construct", () => written(Reflect.construct(v8.Serializer, []), 6));
run("newTarget", () => {
  class X {}
  const x = Reflect.construct(v8.Serializer, [], X);
  v8.Serializer.prototype.writeHeader.call(x);
  return [x instanceof X, x instanceof v8.Serializer, v8.Serializer.prototype.releaseBuffer.call(x).length].join();
});

run("no buffer", () => { class D extends v8.Deserializer {} return new (D as any)(); });
run("wrong receiver", () => { class S extends v8.Serializer {} return v8.Deserializer.prototype.readHeader.call(new S() as any); });
run("prototype receiver", () => { class S extends v8.Serializer {} return S.prototype.writeHeader(); });
run("call", () => (v8.Serializer as any)());
