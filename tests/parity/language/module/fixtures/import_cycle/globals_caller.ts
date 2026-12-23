import { fill, report } from "./globals.ts";
fill(1); report("b1"); fill(2);
let junk: any[] = [];
for (let i = 0; i < 300000; i++) { junk.push({ i, s: "j" + i, o: [i] }); if (junk.length > 1000) junk = []; }
report("b2");
