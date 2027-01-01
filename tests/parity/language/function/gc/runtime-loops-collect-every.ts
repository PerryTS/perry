// A native body the loop could enter directly collects: see runtime-loops-collect.ts.
const MB = 1 << 20;
const long = "x".repeat(MB);
console.log("every", Array.from({ length: 3200 }, () => long).every(btoa as any));
