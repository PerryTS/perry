const r: any = /a/;
const key = ["constructor"][0];
const f = r[key];
console.log(f.apply(r, ["\\p{Nd}", "u"]).test("٣"));
