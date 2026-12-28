// parity-env: PERRY_GC_SCHEDULE_SEED=41
import { createHash } from "node:crypto";
import { PassThrough, Readable, Transform } from "node:stream";
import { pipeline } from "node:stream/promises";

// Every round allocates, so a collection can run at any of its loops.
const work = (rounds: number) => {
  let held: { value: string }[] = [];
  for (let i = 0; i < rounds; i++) held = [...held.slice(-4), { value: `v${i}` }];
  return held.length;
};
const counts = { cleaned: 0, broken: 0, hashed: 0, sent: 0, called: 0, joined: 0 };

async function* source() {
  try {
    for (const part of ["a", "b", "c"]) {
      work(20);
      yield part;
    }
  } finally {
    for (let i = 0; i < 4; i++) {
      await null;
      work(20);
    }
    counts.cleaned++;
  }
}

for (let round = 0; round < 20; round++) {
  for await (const _ of Readable.from(source())) {
    counts.broken++;
    break;
  }

  const digest = await new Promise<string>((resolve) => {
    const hash = createHash("sha256");
    hash.on("data", (data) => resolve(data.toString("hex")));
    hash.end("6b65");
  });
  if (digest === createHash("sha256").update("6b65").digest("hex")) counts.hashed++;

  const upper = new Transform({
    transform(chunk, _encoding, callback) {
      work(20);
      callback(null, String(chunk).toUpperCase());
    },
    flush(callback) {
      work(20);
      callback(null, "!");
    },
  });
  let text = "";
  upper.on("data", (data) => (text += data));
  await new Promise<void>((resolve) => {
    upper.write("x", () => counts.called++);
    upper.cork();
    upper.write("y");
    upper.write("z", "utf8", () => counts.called++);
    upper.uncork();
    upper.end("w", () => resolve());
  });
  if (text === "XYZW!") counts.sent++;

  const joined: string[] = [];
  const last = new PassThrough();
  last.on("data", (data) => joined.push(String(data)));
  await pipeline(Readable.from(["1", "2", "3"]), new PassThrough(), last);
  if (joined.join("") === "123") counts.joined++;
}
console.log(JSON.stringify(counts));
