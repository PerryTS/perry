// Characters of two, three and four bytes before, in and after the classes of
// a CommonJS module that the program loads twice.
const show = (m) => console.log(m.before, new m.First().text(), m.between(), new m.Second().more(), m.last());
const a = require("./fixtures/cjs_class_reload/wide.cjs");
show(a);
delete require.cache[require.resolve("./fixtures/cjs_class_reload/wide.cjs")];
const b = require("./fixtures/cjs_class_reload/wide.cjs");
show(b);
console.log(a.First === b.First, new b.Second() instanceof b.First, new b.Second() instanceof a.First);
