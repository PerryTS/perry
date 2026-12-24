// A single module: a `var` reads `undefined` until something is stored.
console.log(plain, valued, nested, looped, reader());
var plain: any;
var valued: any = 1;
function reader() { return [plain, valued, nested, looped]; }
function writer(value: any) { plain = value; nested = value; looped = value; }
writer("early");
{ var nested: any; }
for (let i = 0; i < 3; i++) {
  var looped: any;
  console.log(i, looped);
  if (i === 0) looped = i + 10;
}
var plain: any;
console.log(plain, valued, nested, looped, reader());
var valued: any = 2;
var plain: any = 3;
console.log(plain, valued, reader());
