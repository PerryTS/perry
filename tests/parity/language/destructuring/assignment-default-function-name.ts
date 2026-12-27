// A default that is an anonymous function definition takes the name of its
// target, in an assignment pattern as in a declaration (ECMA-262 13.15.5.5,
// 13.15.5.6). Only an identifier that is the whole target gives a name.
const show = (label: string, value: any) => console.log(label, JSON.stringify(value.name));

let a: any, b: any, c: any, d: any, e: any, f: any;
[a = () => 1, b = function () {}, c = class {}] = [] as any;
show("arrow", a);
show("function", b);
show("class", c);
[d = (() => 1)] = [undefined] as any;
show("parenthesized default", d);
[e = async () => 1, f = function* () {}] = [] as any;
show("async arrow", e);
show("generator", f);

({ k: a = () => 1, ["l"]: b = class {} } = {} as any);
show("property", a);
show("computed property", b);
[[c = () => 1], { k: d = () => 1 }] = [[], {}] as any;
show("nested in an array", c);
show("nested in an object", d);
[[e = () => 1] = []] = [] as any;
show("nested default", e);
for ([f = () => 1] of [[]] as any) show("for-of head", f);
const result = ([a = () => 1] = [] as any);
show("expression", a);
console.log(result.length);

// Other targets and defaults.
const o: any = {};
[o.x = () => 1, o["y"] = function () {}] = [] as any;
show("member", o.x);
show("computed member", o.y);
[(a) = () => 1] = [] as any;
show("parenthesized target", a);
[a = (0, () => 1)] = [] as any;
show("sequence", a);
[a = function own() {}, b = class Own {}] = [] as any;
show("named function", a);
show("named class", b);
[a = class { static name = "field"; }] = [] as any;
show("static name", a);
const given = [() => 1][0];
[a = () => 1] = [given] as any;
show("no default taken", a);

// The name reaches no function inside the default.
[a = () => () => 1] = [] as any;
show("outer", a);
show("inner", a());

function* generator(): any {
  [a = () => 1, b = yield] = [] as any;
  show("beside a yield", a);
}
const steps = generator();
steps.next();
steps.next();
async function heads() {
  for await ([a = () => 1] of [[]] as any) show("for-await head", a);
}
heads();
