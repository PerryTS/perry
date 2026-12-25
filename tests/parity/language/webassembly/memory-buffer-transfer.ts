// Only the memory may detach its buffer, even when a transfer changes length.
const memory = new WebAssembly.Memory({ initial: 1 });
const buffer = memory.buffer;
const view = new Uint8Array(buffer);
view[0] = 37;
const copy = structuredClone(buffer);
try { buffer.transfer(); } catch (e: any) { console.log(e.name, e.message); }
let reads = 0;
const message = { get bytes() { reads++; return view; } };
try {
  structuredClone(message, { transfer: [copy, buffer] });
} catch (e: any) {
  console.log(e.name, e.message, reads, copy.detached);
}
console.log(Object.getOwnPropertyNames(buffer), copy.transfer().byteLength);
console.log(buffer === memory.buffer, buffer.detached, view.length, view[0]);
memory.grow(1);
const grown = new Uint8Array(memory.buffer);
try { memory.buffer.transferToFixedLength(0); } catch (e: any) { console.log(e.name, e.message); }
console.log(buffer.detached, view.length, grown.length, grown[0]);
