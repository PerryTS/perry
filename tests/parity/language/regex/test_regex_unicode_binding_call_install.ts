const r: any = /a/;
const key = ["constructor"][0];
const C = r[key];
console.log(new C("\\p{L}", "u").test("é"));
const f = r[key];
console.log(f.apply(r, ["\\p{Nd}", "u"]).test("٣"));
