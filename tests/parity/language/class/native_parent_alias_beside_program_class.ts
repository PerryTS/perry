// An import of a node class under another name is that class, whatever class the
// program declares under the exported name.
import { EventEmitter as NodeEventEmitter, EventEmitterAsyncResource as NodeEventEmitterAsyncResource } from "node:events";
import { AsyncLocalStorage as NodeAsyncLocalStorage, AsyncResource as NodeAsyncResource } from "node:async_hooks";
import { Readable as NodeReadable, Writable as NodeWritable, Duplex as NodeDuplex, Transform as NodeTransform, PassThrough as NodePassThrough } from "node:stream";
import { ReadableStream as NodeReadableStream, WritableStream as NodeWritableStream, TransformStream as NodeTransformStream } from "node:stream/web";

function check(label: string, C: any, Base: any, member: string, ...args: any[]) {
  const e = new C(...args);
  console.log(label, e instanceof Base, Object.getPrototypeOf(C) === Base, member in e, "who" in e, C.name);
}

class EarlyEventEmitter extends NodeEventEmitter {}
class EventEmitter { who() { return "program"; } }
class OwnEventEmitter extends EventEmitter {}
class LateEventEmitter extends NodeEventEmitter { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyEventEmitterAsyncResource extends NodeEventEmitterAsyncResource {}
class EventEmitterAsyncResource { who() { return "program"; } }
class OwnEventEmitterAsyncResource extends EventEmitterAsyncResource {}
class LateEventEmitterAsyncResource extends NodeEventEmitterAsyncResource { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyAsyncLocalStorage extends NodeAsyncLocalStorage {}
class AsyncLocalStorage { who() { return "program"; } }
class OwnAsyncLocalStorage extends AsyncLocalStorage {}
class LateAsyncLocalStorage extends NodeAsyncLocalStorage { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyAsyncResource extends NodeAsyncResource {}
class AsyncResource { who() { return "program"; } }
class OwnAsyncResource extends AsyncResource {}
class LateAsyncResource extends NodeAsyncResource { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyReadable extends NodeReadable {}
class Readable { who() { return "program"; } }
class OwnReadable extends Readable {}
class LateReadable extends NodeReadable { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyWritable extends NodeWritable {}
class Writable { who() { return "program"; } }
class OwnWritable extends Writable {}
class LateWritable extends NodeWritable { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyDuplex extends NodeDuplex {}
class Duplex { who() { return "program"; } }
class OwnDuplex extends Duplex {}
class LateDuplex extends NodeDuplex { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyTransform extends NodeTransform {}
class Transform { who() { return "program"; } }
class OwnTransform extends Transform {}
class LateTransform extends NodeTransform { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyPassThrough extends NodePassThrough {}
class PassThrough { who() { return "program"; } }
class OwnPassThrough extends PassThrough {}
class LatePassThrough extends NodePassThrough { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyReadableStream extends NodeReadableStream {}
class ReadableStream { who() { return "program"; } }
class OwnReadableStream extends ReadableStream {}
class LateReadableStream extends NodeReadableStream { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyWritableStream extends NodeWritableStream {}
class WritableStream { who() { return "program"; } }
class OwnWritableStream extends WritableStream {}
class LateWritableStream extends NodeWritableStream { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }
class EarlyTransformStream extends NodeTransformStream {}
class TransformStream { who() { return "program"; } }
class OwnTransformStream extends TransformStream {}
class LateTransformStream extends NodeTransformStream { field = 1; constructor(...args: any[]) { super(...(args as [any])); } }

console.log(new OwnEventEmitter().who());
check("EventEmitter", EarlyEventEmitter, NodeEventEmitter, "on");
check("EventEmitter", LateEventEmitter, NodeEventEmitter, "on");
check("EventEmitter", class extends NodeEventEmitter {}, NodeEventEmitter, "on");
console.log(new OwnEventEmitterAsyncResource().who());
check("EventEmitterAsyncResource", EarlyEventEmitterAsyncResource, NodeEventEmitterAsyncResource, "emitDestroy", { name: "q" });
check("EventEmitterAsyncResource", LateEventEmitterAsyncResource, NodeEventEmitterAsyncResource, "emitDestroy", { name: "q" });
check("EventEmitterAsyncResource", class extends NodeEventEmitterAsyncResource {}, NodeEventEmitterAsyncResource, "emitDestroy", { name: "q" });
console.log(new OwnAsyncLocalStorage().who());
check("AsyncLocalStorage", EarlyAsyncLocalStorage, NodeAsyncLocalStorage, "run");
check("AsyncLocalStorage", LateAsyncLocalStorage, NodeAsyncLocalStorage, "run");
check("AsyncLocalStorage", class extends NodeAsyncLocalStorage {}, NodeAsyncLocalStorage, "run");
console.log(new OwnAsyncResource().who());
check("AsyncResource", EarlyAsyncResource, NodeAsyncResource, "runInAsyncScope", "q");
check("AsyncResource", LateAsyncResource, NodeAsyncResource, "runInAsyncScope", "q");
check("AsyncResource", class extends NodeAsyncResource {}, NodeAsyncResource, "runInAsyncScope", "q");
console.log(new OwnReadable().who());
check("Readable", EarlyReadable, NodeReadable, "read");
check("Readable", LateReadable, NodeReadable, "read");
check("Readable", class extends NodeReadable {}, NodeReadable, "read");
console.log(new OwnWritable().who());
check("Writable", EarlyWritable, NodeWritable, "write");
check("Writable", LateWritable, NodeWritable, "write");
check("Writable", class extends NodeWritable {}, NodeWritable, "write");
console.log(new OwnDuplex().who());
check("Duplex", EarlyDuplex, NodeDuplex, "write");
check("Duplex", LateDuplex, NodeDuplex, "write");
check("Duplex", class extends NodeDuplex {}, NodeDuplex, "write");
console.log(new OwnTransform().who());
check("Transform", EarlyTransform, NodeTransform, "write");
check("Transform", LateTransform, NodeTransform, "write");
check("Transform", class extends NodeTransform {}, NodeTransform, "write");
console.log(new OwnPassThrough().who());
check("PassThrough", EarlyPassThrough, NodePassThrough, "write");
check("PassThrough", LatePassThrough, NodePassThrough, "write");
check("PassThrough", class extends NodePassThrough {}, NodePassThrough, "write");
console.log(new OwnReadableStream().who());
check("ReadableStream", EarlyReadableStream, NodeReadableStream, "getReader");
check("ReadableStream", LateReadableStream, NodeReadableStream, "getReader");
check("ReadableStream", class extends NodeReadableStream {}, NodeReadableStream, "getReader");
console.log(new OwnWritableStream().who());
check("WritableStream", EarlyWritableStream, NodeWritableStream, "getWriter");
check("WritableStream", LateWritableStream, NodeWritableStream, "getWriter");
check("WritableStream", class extends NodeWritableStream {}, NodeWritableStream, "getWriter");
console.log(new OwnTransformStream().who());
check("TransformStream", EarlyTransformStream, NodeTransformStream, "readable");
check("TransformStream", LateTransformStream, NodeTransformStream, "readable");
check("TransformStream", class extends NodeTransformStream {}, NodeTransformStream, "readable");
