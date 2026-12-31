// A method of `Buffer.prototype` that becomes read-only or an accessor after
// another method (or itself) was deleted: `buf[name] = v` obeys it.
import { Buffer } from "node:buffer";

const put = (o: any, k: any, v: any) => {
  try {
    o[k] = v;
    return "ok";
  } catch (e: any) {
    return e.name;
  }
};
const proto: any = Buffer.prototype;
const method = proto.readInt16LE;
const show = (label: string, name: string) => {
  const buf: any = Buffer.alloc(1);
  const child: any = Object.create(proto);
  console.log(label, put(buf, name, 3), Object.hasOwn(buf, name), put(child, name, 3), Object.hasOwn(child, name));
};

delete proto.readInt16LE;
show("deleted", "readInt16LE");
proto.readInt16LE = method;
show("restored", "readInt16LE");
Object.defineProperty(proto, "readInt16LE", { value: method, writable: false, configurable: true });
show("restored, read-only", "readInt16LE");
Object.defineProperty(proto, "readInt8", { writable: false });
show("read-only", "readInt8");
Object.defineProperty(proto, "readInt8", { writable: true });
show("writable again", "readInt8");
Object.defineProperty(proto, "readUInt8", { set(v) { console.log("set", v); }, configurable: true });
show("setter", "readUInt8");
Object.freeze(proto);
show("frozen", "writeInt8");
