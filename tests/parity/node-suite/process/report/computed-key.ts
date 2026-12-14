// process.report reached only through a run-time key: the program never
// spells the member, so the diagnostics follow the read of `process` itself.
const key = ["re", "port"].join("");
const report = (process as any)[key];
console.log("is object:", typeof report === "object" && report !== null);
console.log("getReport:", typeof report.getReport);
const r = report.getReport();
console.log("header:", typeof r.header === "object", typeof r.header.nodejsVersion);
console.log("javascriptHeap:", typeof r.javascriptHeap === "object");
