// parity-node-argv: --js-defer-import-eval
// A module that has started and waits at its top-level await is not ready for a
// read of its deferred namespace, nor is a module that requests it (#17436).
import defer * as reads from "./fixtures/import_defer/awaits_reads.ts";
import defer * as user from "./fixtures/import_defer/uses_awaits_reads.ts";
import { flush } from "./fixtures/import_defer/log.ts";
import { read } from "./fixtures/import_defer/read.ts";

flush("dependencies");
read("reads", () => (reads as any).value);
read("user", () => (user as any).value);
flush("entry");
