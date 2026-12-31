// A module removed from require.cache is evaluated again, and its classes with
// it: also those that read nothing of the module.
const a = require("./fixtures/cjs_class_reload/leaf.cjs");
delete require.cache[require.resolve("./fixtures/cjs_class_reload/leaf.cjs")];
const b = require("./fixtures/cjs_class_reload/leaf.cjs");
console.log(a === b, new a() instanceof b, a.prototype === b.prototype);
a.tag = 1; a.prototype.z = 2; console.log(b.tag, new b().z);
const c = require("./fixtures/cjs_class_reload/family.cjs"); c.K.n = 5;
delete require.cache[require.resolve("./fixtures/cjs_class_reload/family.cjs")];
const d = require("./fixtures/cjs_class_reload/family.cjs");
console.log(c.K === d.K, d.K.n, c.make() instanceof c.K, c.make() instanceof d.K, d.make() instanceof d.K);
const fresh = (p) => { const r = require.resolve(p); delete require.cache[r]; return require(p); };
console.log(fresh("./fixtures/cjs_class_reload/leaf.cjs") === fresh("./fixtures/cjs_class_reload/leaf.cjs"));
const one = require("./fixtures/cjs_class_reload/named.cjs");
one.make();
const two = fresh("./fixtures/cjs_class_reload/named.cjs");
two.make(); two.make();
console.log(one.Counter.made, two.Counter.made, two.Counter.name, one.make() instanceof two.Counter);
