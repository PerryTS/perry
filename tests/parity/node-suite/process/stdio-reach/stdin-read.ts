// K-B1: reading process.stdin (at EOF).
let n = 0;
process.stdin.on("data", (d) => {
  n += d.length;
});
process.stdin.on("end", () => console.log("end", n));
