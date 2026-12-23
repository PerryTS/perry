// @ts-nocheck
import { f, kill, read } from "./kill_a.ts";
console.log("kill b", typeof f, read(), f());
kill();
console.log("kill b after", typeof f, read());
