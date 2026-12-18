function livePayload() { return 61; }
function otherPayload() { return 17; }
const s: any = JSON.parse('{"toString":null}');
s.toString = livePayload;
const a: any = {data:s};
const out: any = {toString:otherPayload};
for(const k in a.data) out[k]=a.data[k];
const result = out.toString();
console.log(typeof result, result, result + 1);
