// K-B1: a discarded process.stdout.on(..) registers without the stream.
process.stdout.on("drain", () => {});
process.stdout.on("resize", () => {});
process.stdout.write("after on\n");
