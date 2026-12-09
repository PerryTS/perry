const r: any = /a/;
const key = ["constructor"][0];
const box: any = { m: r[key] };
console.log(box.m("\\p{L}", "u").test("é"));
