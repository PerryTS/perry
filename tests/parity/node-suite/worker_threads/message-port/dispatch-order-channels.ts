import { BroadcastChannel, MessageChannel } from "node:worker_threads";

// Message listeners of several ports run in the order the ports were created,
// each port's whole queue at once; a message posted back to an earlier port
// waits for the next turn.
function ports(): Promise<void> {
  return new Promise((resolve) => {
    const channels = Array.from({ length: 4 }, () => new MessageChannel());
    const log: string[] = [];
    const all = channels.flatMap((channel) => [channel.port1, channel.port2]);
    all.forEach((port, index) => {
      port.on("message", (value) => {
        log.push(`${index}:${value}`);
        if (value === "back") {
          channels[0].port2.postMessage("reply");
        }
        if (value === "reply") {
          console.log("ports:", log.join(" "));
          all.forEach((open) => open.close());
          resolve();
        }
      });
    });
    for (const index of [5, 0, 7, 2, 4, 1, 6, 3]) {
      all[index].postMessage(index === 2 ? "back" : "x");
    }
    all[5].postMessage("y");
  });
}

function broadcast(): Promise<void> {
  return new Promise((resolve) => {
    const log: string[] = [];
    const channels = Array.from(
      { length: 6 },
      () => new BroadcastChannel("dispatch-order"),
    );
    channels.forEach((channel, index) => {
      channel.onmessage = (event: any) => {
        log.push(`${index}:${event.data}`);
        if (log.length === 10) {
          console.log("broadcast:", log.join(" "));
          channels.forEach((open) => open.close());
          resolve();
        }
      };
    });
    channels[3].postMessage("p");
    channels[0].postMessage("q");
  });
}

ports()
  .then(broadcast)
  .catch((error) => console.log("unexpected:", error?.name, error?.message));
