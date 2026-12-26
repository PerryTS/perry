// pipeline() into process.stdout writes and calls back.
import { pipeline, Readable } from "node:stream";

// Stays so when the callback never runs.
process.exitCode = 1;
pipeline(Readable.from(["to ", "stdout\n"]), process.stdout, (error) => {
  process.exitCode = error ? 1 : 0;
});
