"use strict";

function write(view: any, key: any, value: number) {
  try {
    view[key] = value;
    console.log("stored", view[key]);
  } catch (e: any) {
    console.log(e.constructor.name);
  }
}

for (const view of [new Uint8Array(2), new Uint16Array(2)]) {
  write(view, "BYTES_PER_ELEMENT", 1);
  write(view, Symbol.toStringTag, 1);
  write(view, "existing", 3);
  Object.preventExtensions(view);
  write(view, "existing", 5);
  write(view, "newKey", 7);
  write(view, undefined, 9);
  write(view, Symbol("fresh"), 1);
  write(view, 1, 4);
  write(view, 2, 5);
  console.log(view.BYTES_PER_ELEMENT, Object.keys(view).join());
}

const bytes = new Uint8Array(8);
const keys = [0, 3];
Object.preventExtensions(bytes);
function put(i: number) {
  const k: any = keys[i];
  try {
    bytes[k] = 5;
    console.log("stored");
  } catch (e: any) {
    console.log(e.constructor.name);
  }
}
put(1);
put(5);
console.log(bytes.join());
