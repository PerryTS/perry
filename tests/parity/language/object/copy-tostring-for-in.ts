function livePayload() { return 61; }
function otherPayload() { return 17; }
const s: any = JSON.parse('{}');
s.toString = livePayload;
const a: any = {data:s};
const out: any = {toString:otherPayload};
for(const k in a.data) out[k]=a.data[k];
console.log(out.toString());
