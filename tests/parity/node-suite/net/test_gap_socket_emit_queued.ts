import * as net from "node:net";

const socket = new net.Socket();
const failure = new Error("cancel");
socket.once("error", err => console.log("listener", err === failure));
const emit = socket.emit;
socket.destroy(failure);
socket.emit = function (event, ...args) {
  console.log(event, this === socket, args.length, args[0] === failure);
  return emit.call(this, event, ...args);
};
