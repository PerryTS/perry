// A call of a member that a typed array, Buffer, DataView or ArrayBuffer does not
// have, or that is no function, throws a TypeError that names the callee as the
// program wrote it.
const kinds: Record<string, () => any> = {
  Uint8Array: () => new Uint8Array(2),
  Uint8ClampedArray: () => new Uint8ClampedArray(2),
  Buffer: () => Buffer.alloc(2),
  Int8Array: () => new Int8Array(2),
  Float64Array: () => new Float64Array(2),
  BigInt64Array: () => new BigInt64Array(2),
  DataView: () => new DataView(new ArrayBuffer(8)),
  ArrayBuffer: () => new ArrayBuffer(8),
  SharedArrayBuffer: () => new SharedArrayBuffer(8),
};
let kind = "";
function show(run: () => unknown) {
  try {
    console.log(kind, "returned", String(run()));
  } catch (e) {
    console.log(kind, (e as Error).name, (e as Error).message);
  }
}
const pick = (x: any): any => x;

function forms(view: any) {
  const box = { field: view, own: { view } };
  const list = [view];
  const get = () => view;
  const holder = new (class {
    field = view;
    run() { this.field.missing(); }
  })();
  show(() => view.missing());
  show(() => view.missing(1, 2));
  show(() => view.missing(...[1, 2]));
  show(() => view["missing"]());
  show(() => view[pick("missing")]());
  show(() => view?.missing());
  show(() => box.field.missing());
  show(() => box.own.view.missing());
  show(() => list[0].missing());
  show(() => get().missing());
  show(() => holder.run());
  show(() => view.length());
  show(() => view.byteLength());
  show(() => view.push(1));
  show(() => box.field.flat());
  show(() => view.charCodeAt(0));
}
function owned(view: any) {
  view.number = 1;
  view.nothing = undefined;
  view.object = {};
  view.none = null;
  view.works = () => "called";
  show(() => view.number());
  show(() => view.nothing());
  show(() => view.object());
  show(() => view.none());
  show(() => view.works());
}
for (kind in kinds) {
  forms(kinds[kind]());
  owned(kinds[kind]());
}

// The same calls where the program declares the receiver's type.
function bytes(typed: Uint8Array) {
  show(() => (typed as any).missing());
  show(() => (typed as any).length());
  show(() => (typed as any).push(1));
}
function buffer(typed: Buffer) {
  show(() => (typed as any).missing());
  show(() => (typed as any).length());
}
function ints(typed: Int8Array) {
  const get = (): Int8Array => typed;
  show(() => (typed as any).missing());
  show(() => (typed as any).missing(1, "a", {}, []));
  show(() => (typed as any).length());
  show(() => (typed as any).push(1));
  show(() => (typed as any).hasOwnProperty(0));
  show(() => (get() as any).missing());
  show(() => (new Int8Array(2) as any).missing());
}
function floats(typed: Float64Array) {
  show(() => (typed as any).missing());
  show(() => (typed as any).concat([1]));
  show(() => typed.at(0));
}
function dataView(typed: DataView) {
  show(() => (typed as any).missing());
  show(() => (typed as any).byteLength());
}
kind = "declared";
bytes(new Uint8Array(2));
buffer(Buffer.alloc(2));
ints(new Int8Array(2));
floats(new Float64Array(2));
dataView(new DataView(new ArrayBuffer(8)));

// A method the program adds to the prototype is found from both forms.
(Int8Array.prototype as any).missing = function () { return "added " + this.length; };
ints(new Int8Array(3));
forms(new Int8Array(3));

// A replaced Buffer method that is no function.
kind = "written";
const read = Buffer.prototype.readUInt8;
const written: any = Buffer.alloc(2);
(Buffer.prototype as any).readUInt8 = 5;
show(() => written.readUInt8(0));
Buffer.prototype.readUInt8 = read;
show(() => written.readUInt8(0));
