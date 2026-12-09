// A negative number needle is a byte too: Node searches for `val >>> 0 & 0xff`.
import { Buffer } from "node:buffer";

const buf = Buffer.from([0x00, 0xff, 0x01, 0xff]);
for (const needle of [-0, -1, -255, -257, -1.5]) {
  console.log(needle, buf.indexOf(needle), buf.lastIndexOf(needle), buf.includes(needle));
}
