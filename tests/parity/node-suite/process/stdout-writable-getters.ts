// process.stdout / process.stderr read the Writable getters of their prototype
// chain; each result has the type node documents.
for (const [n, s] of [["stdout", process.stdout], ["stderr", process.stderr]] as const) {
  const o = s as any;
  for (const k of ["closed", "destroyed", "writable", "writableEnded", "writableFinished", "writableNeedDrain", "writableObjectMode"]) {
    console.log(n, k, typeof o[k]);
  }
  for (const k of ["writableCorked", "writableLength", "writableHighWaterMark"]) {
    console.log(n, k, typeof o[k]);
  }
  console.log(n, "errored", o.errored === null || o.errored instanceof Error);
}
