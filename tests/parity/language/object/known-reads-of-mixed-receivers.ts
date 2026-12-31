// Reads whose receivers have no one value: two classes with two numbers on their
// prototypes, or an instance beside a primitive, which reads its own prototype.
// The stores come first, so that nothing else forbids the constant.
const show = (...v: any[]) => console.log(...v.map(String));
class A { a = 1; }
class B { b = 1; }
(A.prototype as any).DB = 26;
(B.prototype as any).DB = 27;
const never = process.argv.length > 40;
const n = process.argv.length + 1;

const aOrB: any = never ? new A() : new B(), bOrA: any = never ? new B() : new A();
show("two classes", aOrB.DB, bOrA.DB);
for (let i = 0; i < n; i++) { const o: any = i & 1 ? new B() : new A(); show("two classes", o.DB); }

const aOrText: any = never ? new A() : "text";
const aOrNumber: any = never ? new A() : 5;
const aOrTrue: any = never ? new A() : true;
show("primitive", aOrText.DB, aOrNumber.DB, aOrTrue.DB);
for (let i = 0; i < n; i++) { const o: any = i & 1 ? "text" : new A(); show("primitive", o.DB); }
const list: any[] = [new A(), "text"];
for (let i = 0; i < n; i++) show("primitive", list[i & 1].DB);
