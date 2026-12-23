import * as net from "node:net";
import { EventEmitter } from "node:events";

const g: string[] = [];
const source = new net.Socket();
const dest = new net.Socket();
dest.emit = function (e, ...a) {
  g.push(e);
  console.log(this === dest, a[0] === source, a.length);
  if (e === "unpipe") console.log(a[1].hasUnpiped);
  return EventEmitter.prototype.emit.call(this, e, ...a);
};
source.pipe(dest);
source.unpipe(dest);
console.log(g.length, g.join(" "));
