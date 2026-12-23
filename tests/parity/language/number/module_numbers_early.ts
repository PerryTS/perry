// R-NUM-GLOBAL: reads that run before the first store.
function probeV() { return v + 1; }
function probeVt() { return typeof w; }
function probeL() { return l + 1; }
function probeK() { return k + 1; }
console.log(probeV(), probeVt());
try { console.log(probeL()); } catch (e: any) { console.log(e.constructor.name); }
try { console.log(probeK()); } catch (e: any) { console.log(e.constructor.name); }
var v = 5;
var w = 6;
let l = 7;
const k = 8;
console.log(probeV(), probeVt(), probeL(), probeK());
