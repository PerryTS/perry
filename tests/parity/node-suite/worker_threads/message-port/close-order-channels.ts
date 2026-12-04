import { MessageChannel, receiveMessageOnPort } from "node:worker_threads";

// Order of `close` events across several channels. `close()` pushes its port
// on a list that one event-loop turn runs last-in first-out; each peer closes
// in the next turn, which visits ports in creation order and pushes them on
// that list again.
const keepAlive = setInterval(() => {}, 1000);

type Ports = { a: any; b: any; c: any; d: any; log: string[] };

function run(
  name: string,
  closes: number,
  body: (ports: Ports) => void,
  settleMs = 0,
): Promise<void> {
  return new Promise((resolve) => {
    const first = new MessageChannel();
    const second = new MessageChannel();
    const log: string[] = [];
    const ports: any = {
      a: first.port1,
      b: first.port2,
      c: second.port1,
      d: second.port2,
      log,
    };
    let seen = 0;
    let finishing = false;
    for (const id of ["a", "b", "c", "d"]) {
      ports[id].on("close", () => {
        log.push(id);
        seen += 1;
        if (seen === closes && !finishing) {
          finishing = true;
          const finish = () => {
            console.log(`${name}: ${log.join(" ")}`);
            resolve();
          };
          if (settleMs > 0) {
            setTimeout(finish, settleMs);
          } else {
            finish();
          }
        }
      });
    }
    body(ports);
  });
}

async function sixChannels(): Promise<void> {
  const log: string[] = [];
  const channels = Array.from({ length: 6 }, () => new MessageChannel());
  await new Promise<void>((resolve) => {
    channels.forEach((channel, index) => {
      for (const side of ["port1", "port2"] as const) {
        channel[side].on("close", () => {
          log.push(`${index}${side === "port1" ? "a" : "b"}`);
          if (log.length === 12) {
            resolve();
          }
        });
      }
    });
    for (const index of [3, 0, 5, 1, 4, 2]) {
      const channel = channels[index];
      (index % 2 === 1 ? channel.port2 : channel.port1).close();
    }
  });
  console.log(`six channels: ${log.join(" ")}`);
}

async function main() {
  await run("close a, c", 4, ({ a, c }) => {
    a.close();
    c.close();
  });
  await run("close b, c", 4, ({ b, c }) => {
    b.close();
    c.close();
  });
  await run("close d, a", 4, ({ a, d }) => {
    d.close();
    a.close();
  });
  await run("close b, a, d, c", 4, ({ a, b, c, d }) => {
    b.close();
    a.close();
    d.close();
    c.close();
  });
  await run("close a, c, a", 4, ({ a, c }) => {
    a.close();
    c.close();
    a.close();
  });
  await run("close d, a, peers listening", 4, ({ a, b, d }) => {
    b.on("message", () => {});
    d.on("message", () => {});
    d.close();
    a.close();
  });
  await run("close d, a in a message listener", 4, ({ a, b, d, log }) => {
    b.on("message", () => {
      log.push("message");
      d.close();
      a.close();
    });
    a.postMessage(1);
  });
  await run("close the dispatching port", 4, ({ a, b, c, log }) => {
    b.on("message", (value: number) => {
      log.push(`message${value}`);
      if (value === 1) {
        b.close();
        c.close();
      }
    });
    a.postMessage(1);
    a.postMessage(2);
  });
  await run("a peer before a later listener", 4, ({ a, c, d, log }) => {
    c.on("message", () => {
      log.push("message");
      c.close();
    });
    a.on("close", () => d.postMessage(1));
    a.close();
  });
  await run("a peer after an earlier listener", 4, ({ a, b, c, log }) => {
    a.on("message", () => {
      log.push("message");
      a.close();
    });
    c.on("close", () => b.postMessage(1));
    c.close();
  });
  await run("close c in a close listener", 4, ({ a, c }) => {
    a.on("close", () => c.close());
    a.close();
  });
  await run("close c, b in a close listener", 4, ({ a, b, c }) => {
    a.on("close", () => {
      c.close();
      b.close();
    });
    a.close();
  });
  await run("queued messages, peer listening", 4, ({ a, b, c, log }) => {
    b.on("message", (value: number) => log.push(`message${value}`));
    a.postMessage(1);
    a.postMessage(2);
    a.close();
    c.close();
  });
  await run(
    "queued message, peer not listening",
    3,
    ({ a, c }) => {
      a.postMessage(1);
      a.close();
      c.close();
    },
    50,
  );
  await run("read between close and its event", 2, ({ a, b, log }) => {
    b.postMessage("queued");
    a.close();
    log.push(`read:${receiveMessageOnPort(a)?.message}`);
  });
  await sixChannels();
}

main()
  .catch((error) => console.log("unexpected:", error?.name, error?.message))
  .finally(() => clearInterval(keepAlive));
