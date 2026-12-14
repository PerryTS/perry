// K-B1: globalThis.process read by name reaches the stdio streams.
globalThis.process.stdout.write("global this\n");
console.log(globalThis.process.platform === process.platform);
