function livePayload() { return 61; }
function otherPayload() { return 17; }
const s: any = JSON.parse('{}');
Object.defineProperty(s, 'toString', { value: livePayload, enumerable: true });
const a: any = {data:s};
const out: any = {toString:otherPayload};
for(const k in a.data) out[k]=a.data[k];
const result = out.toString();
console.log(typeof result, result, result + 1);
