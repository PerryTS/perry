// A program class imported or declared under the name of a node class is the
// parent, not the node class.
import EventEmitter from "./fixtures/native_named_base.ts";
import EventEmitterAsyncResource from "./fixtures/native_named_base.ts";
import ReadableStream, { Transform } from "./fixtures/native_named_base.ts";

class A extends EventEmitter {}
class B extends EventEmitterAsyncResource { constructor() { super("b"); } }
class C extends ReadableStream { constructor() { super("c"); } }
class D extends Transform { constructor() { super("d"); } }
const E = class extends EventEmitter { constructor() { super("e"); } };
console.log(new A().who(), new B().who(), new C().who(), new D().who(), new E().who());
console.log(new A() instanceof EventEmitter, (new A() as any).on, (new C() as any).getReader);

class Readable { who() { return "local"; } }
class F extends Readable {}
class G extends F { constructor() { super(); } }
console.log(new F().who(), new G().who(), (new F() as any).pipe);
