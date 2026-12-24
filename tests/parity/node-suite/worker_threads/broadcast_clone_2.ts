// Focused worker_threads regressions from the #6763 parity umbrella. These assertions keep the
// already-fixed increments in the normal integration suite instead of relying only on the full Node
// differential run.
import { BroadcastChannel, MessageChannel } from "node:worker_threads";

const channel = new MessageChannel();
const nodePortEvents: string[] = [];
const portEvents: string[] = [];
function removed(value: string) {
  nodePortEvents.push(`removed:${value}`);
}
channel.port2.on("message", removed);
channel.port2.off("message", removed);
channel.port2.once("message", (value) => nodePortEvents.push(`once:${value}`));
channel.port2.on("message", (value) => {
  nodePortEvents.push(`regular:${value}`);
  if (value === "second") {
    console.log("node port:", nodePortEvents.join(","));
  }
});
channel.port2.on("close", (event) => console.log("close:", event.type));
channel.port2.addEventListener(
  "message",
  (event) => portEvents.push(`once:${event.data}`),
  { once: true },
);
channel.port2.addEventListener("message", (event) => {
  portEvents.push(`regular:${event.data}`);
  if (event.data === "second") {
    console.log("port:", portEvents.join(","));
    channel.port1.close();
    channel.port2.close();
  }
});
channel.port1.postMessage("first");
channel.port1.postMessage("second");

const sender = new BroadcastChannel("once-regression");
const receiver = new BroadcastChannel("once-regression");
const broadcastEvents: string[] = [];
receiver.addEventListener(
  "message",
  (event) => broadcastEvents.push(`once:${event.data}`),
  { once: true },
);
receiver.addEventListener("message", (event) => {
  broadcastEvents.push(`regular:${event.data}`);
  if (event.data === "second") {
    console.log("broadcast:", broadcastEvents.join(","));
    sender.close();
    receiver.close();
  }
});
sender.postMessage("first");
sender.postMessage("second");
