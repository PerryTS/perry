// K-B1: globalThis.process reaches the stdio streams.
const g: any = globalThis;
g.process.stdout.write("global\n");
