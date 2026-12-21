function livePayload() { return 61; }
function otherPayload() { return 17; }
const s: any = JSON.parse('{}');
s.toString = livePayload;
const a: any = {data:s};
const out: any = {toString:otherPayload};
for(const k of Object.keys(a.data)) out[k]=a.data[k];
const result = out.toString();
console.log(typeof result, result, result + 1);
console.log(out.toString().toString(16));
