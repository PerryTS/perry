const r: any = /a/;
const key = ["constructor"][0];
const f = r[key];
const box: any = { m: f };
console.log(box.m("\\p{L}", "u").test("é"));
