import * as dgram from "node:dgram";

dgram.createSocket("udp4").bind(0);
console.log("bind returned");
