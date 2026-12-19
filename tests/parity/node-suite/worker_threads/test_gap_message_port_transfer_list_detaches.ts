// A transfer list detaches the buffer of every view of it: after the post a
// read of the typed array gives undefined, a store is dropped, the length is 0.
// The global MessageChannel and the node:worker_threads one; sizes below and
// above 4096 bytes; the loops use literal bounds, so a fixed
// length would prove every index in bounds.
import { MessageChannel as WtChannel } from "node:worker_threads";

function port_list_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, [sub.buffer]);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-list", 64, ta.length, sum, undef, sum2, undef2);
}

function port_options_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, { transfer: [sub.buffer] });
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-options", 64, ta.length, sum, undef, sum2, undef2);
}

function port_list_8192(): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, [sub.buffer]);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 8192; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-list", 8192, ta.length, sum, undef, sum2, undef2);
}

function port_options_8192(): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, { transfer: [sub.buffer] });
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 8192; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-options", 8192, ta.length, sum, undef, sum2, undef2);
}

function port_wt_list_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new WtChannel();
  ch.port1.postMessage(0, [sub.buffer]);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-wt-list", 64, ta.length, sum, undef, sum2, undef2);
}

function port_wt_list_8192(): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new WtChannel();
  ch.port1.postMessage(0, [sub.buffer]);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 8192; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-wt-list", 8192, ta.length, sum, undef, sum2, undef2);
}

// The list is read through @@iterator: a Set, the options form holding a Set,
// a generator and an Array whose @@iterator was replaced are transfer lists
// too, and what they yield is detached.
function port_set_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, new Set([sub.buffer]) as any);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-set", 64, ta.length, sum, undef, sum2, undef2);
}

function port_set_option_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, { transfer: new Set([sub.buffer]) } as any);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-set-option", 64, ta.length, sum, undef, sum2, undef2);
}

function port_generator_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, (function* () { yield sub.buffer; })() as any);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-generator", 64, ta.length, sum, undef, sum2, undef2);
}

function port_replaced_iterator_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  // Node reads an Array by index, so the Array holds the buffer as well.
  const list: any = [sub.buffer];
  list[Symbol.iterator] = function* () { yield sub.buffer; };
  const ch = new MessageChannel();
  ch.port1.postMessage(0, list);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 64; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 64; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-replaced-iterator", 64, ta.length, sum, undef, sum2, undef2);
}

function port_set_8192(): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const ch = new MessageChannel();
  ch.port1.postMessage(0, new Set([sub.buffer]) as any);
  ch.port1.close();
  let sum = 0;
  let undef = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef++;
    else sum += v;
  }
  for (let i = 0; i < 8192; i++) ta[i] = 9;
  let sum2 = 0;
  let undef2 = 0;
  for (let i = 0; i < 8192; i++) {
    const v = ta[i];
    if (v === undefined) undef2++;
    else sum2 += v;
  }
  console.log("port-set", 8192, ta.length, sum, undef, sum2, undef2);
}

// Control: BroadcastChannel.prototype.postMessage(message) has no transfer
// list; a second argument is ignored and the buffer stays attached.
function broadcast_64(): void {
  const ta = new Uint8Array(64);
  for (let i = 0; i < 64; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const bc = new BroadcastChannel("detach-fixture");
  (bc as any).postMessage(0, [sub.buffer]);
  bc.close();
  let sum = 0;
  for (let i = 0; i < 64; i++) sum += ta[i];
  console.log("broadcast", 64, ta.length, sum);
}

// Control: BroadcastChannel.prototype.postMessage(message) has no transfer
// list; a second argument is ignored and the buffer stays attached.
function broadcast_8192(): void {
  const ta = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) ta[i] = (i * 7 + 3) & 255;
  const sub = ta.subarray(1, 3);
  const bc = new BroadcastChannel("detach-fixture");
  (bc as any).postMessage(0, [sub.buffer]);
  bc.close();
  let sum = 0;
  for (let i = 0; i < 8192; i++) sum += ta[i];
  console.log("broadcast", 8192, ta.length, sum);
}

port_list_64();
port_options_64();
port_list_8192();
port_options_8192();
port_wt_list_64();
port_wt_list_8192();
port_set_64();
port_set_option_64();
port_generator_64();
port_replaced_iterator_64();
port_set_8192();
broadcast_64();
broadcast_8192();
