// Focused worker_threads regressions from the #6763 parity umbrella. These assertions keep the
// already-fixed increments in the normal integration suite instead of relying only on the full Node
// differential run.
import {
  BroadcastChannel,
  markAsUncloneable,
  MessageChannel,
  receiveMessageOnPort,
} from "node:worker_threads";

function outcome(fn: () => void): string {
  try {
    fn();
    return "ok";
  } catch (error: any) {
    return `${error?.name} ${error?.code ?? ""}`;
  }
}

const sender = new BroadcastChannel("clone");
const receiver = new BroadcastChannel("clone");
const view = new Uint8Array([3, 1, 4]);
sender.postMessage(view);
view[0] = 9;
const broadcastPacket = receiveMessageOnPort(receiver);
const cloned = broadcastPacket?.message;
console.log(
  "typed",
  cloned instanceof Uint8Array,
  cloned.join(","),
  view.join(","),
);
Object.defineProperty(Uint8Array.prototype, "__cloneReceiver", {
  configurable: true,
  get() {
    return this === cloned;
  },
});
console.log("typed-getter-this", cloned.__cloneReceiver);
delete (Uint8Array.prototype as any).__cloneReceiver;

const ints = new Int32Array([-1, 2147483647]);
sender.postMessage(ints);
ints[0] = 7;
const intsPacket = receiveMessageOnPort(receiver);
const clonedInts = intsPacket?.message;
console.log(
  "int32",
  clonedInts instanceof Int32Array,
  clonedInts.join(","),
  ints.join(","),
);
Object.defineProperty(Int32Array.prototype, "__cloneReceiver", {
  configurable: true,
  get() {
    return this === clonedInts;
  },
});
console.log("int32-getter-this", clonedInts.__cloneReceiver);
delete (Int32Array.prototype as any).__cloneReceiver;

const bigs = new BigUint64Array([
  18446744073709551615n,
  9007199254740993n,
]);
sender.postMessage(bigs);
bigs[0] = 1n;
const bigsPacket = receiveMessageOnPort(receiver);
const clonedBigs = bigsPacket?.message;
console.log(
  "biguint64",
  clonedBigs instanceof BigUint64Array,
  clonedBigs.join(","),
  bigs.join(","),
);

const channel = new MessageChannel();
console.log(
  "broadcast-port",
  outcome(() => sender.postMessage({ port: channel.port1 })),
);
sender.close();
console.log("closed", outcome(() => sender.postMessage("late")));
receiver.close();

const root = { value: 1 };
markAsUncloneable(root);
console.log("marked-root", outcome(() => channel.port1.postMessage(root)));
const nested = { value: 2 };
markAsUncloneable(nested);
console.log(
  "marked-nested",
  outcome(() => channel.port1.postMessage({ nested })),
);

const buffer = new ArrayBuffer(4);
markAsUncloneable(buffer);
console.log("arraybuffer-post", outcome(() => channel.port1.postMessage(buffer)));
const portPacket = receiveMessageOnPort(channel.port2);
console.log(
  "arraybuffer-clone",
  portPacket?.message instanceof ArrayBuffer,
  portPacket?.message?.byteLength,
  buffer.byteLength,
);
channel.port1.close();
channel.port2.close();
