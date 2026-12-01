// An Intl service called without `new` inside a class constructor has no
// new.target of its own: the enclosing construction's does not name the
// service's prototype, and a [[Construct]]-only service throws.
class Outer {
    own: string[] = [];
    constructor() {
        for (const name of ["NumberFormat", "DateTimeFormat", "Collator"]) {
            const service = (Intl as any)[name];
            const object = service();
            this.own.push(name, String(Object.getPrototypeOf(object) === service.prototype));
            this.own.push(typeof object.resolvedOptions().locale);
            const bare = service;
            this.own.push(String(Object.getPrototypeOf(bare()) === service.prototype));
        }
        for (const name of ["Segmenter", "ListFormat", "RelativeTimeFormat", "PluralRules", "Locale"]) {
            const service = (Intl as any)[name];
            try {
                service("en");
                this.own.push(name, "no throw");
            } catch (e) {
                this.own.push(name, (e as Error).constructor.name);
            }
            const object = new service("en");
            this.own.push(String(Object.getPrototypeOf(object) === service.prototype));
        }
        this.own.push(typeof Intl.DateTimeFormat().resolvedOptions().timeZone);
    }
}
// A dynamic construct publishes new.target for the whole constructor body.
const classes: Record<string, any> = { Outer };
const key = process.argv.length > 99 ? "none" : "Outer";
console.log(new classes[key]().own.join(" "));
console.log(Reflect.construct(classes[key], []).own.length);

// An explicit newTarget still picks the prototype.
function Custom() {}
for (const name of ["NumberFormat", "DateTimeFormat", "Collator", "ListFormat", "PluralRules", "Locale"]) {
    const made = Reflect.construct((Intl as any)[name], ["en"], Custom);
    console.log(name, Object.getPrototypeOf(made) === Custom.prototype);
}
function NoPrototype() {}
(NoPrototype as any).prototype = null;
console.log(Object.getPrototypeOf(Reflect.construct(Intl.Segmenter, ["en"], NoPrototype)) === Intl.Segmenter.prototype);
class Sub extends Intl.NumberFormat {}
const sub = new Sub("en");
console.log(Object.getPrototypeOf(sub) === Sub.prototype, sub.format(1234));
const Proxied: any = new Proxy(Intl.PluralRules, {});
console.log(new Proxied("en").select(1));
const Bound: any = Intl.Segmenter.bind(null);
console.log(Object.getPrototypeOf(new Bound("en")) === Intl.Segmenter.prototype);
