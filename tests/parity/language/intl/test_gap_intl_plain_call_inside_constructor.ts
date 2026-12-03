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

// An explicit receiver does not make a call a construct.
class Receiver {
    own: string[] = [];
    constructor() {
        for (const name of ["NumberFormat", "DateTimeFormat", "Collator"]) {
            const service = (Intl as any)[name];
            for (const object of [service.call(this, "en"), Reflect.apply(service, this, ["en"])]) {
                this.own.push(name, typeof object.resolvedOptions, String(Object.getPrototypeOf(object) === service.prototype));
            }
        }
        for (const name of ["Segmenter", "ListFormat", "RelativeTimeFormat", "PluralRules", "Locale", "DurationFormat"]) {
            const service = (Intl as any)[name];
            for (const call of [() => service.call(this, "en"), () => Reflect.apply(service, this, ["en"]), () => service.bind(this)("en")]) {
                try {
                    call();
                    this.own.push(name, "no throw");
                } catch (e) {
                    this.own.push(name, (e as Error).constructor.name);
                }
            }
        }
    }
}
classes.Receiver = Receiver;
const receiver = process.argv.length > 99 ? "none" : "Receiver";
console.log(new classes[receiver]().own.join(" "));
console.log(Reflect.construct(classes[receiver], [], Custom).own.join(" "));

// Nor does the construction of the same service around it.
const seen: string[] = [];
const options = {
    get granularity() {
        try {
            (Intl.Segmenter as any)("en");
            seen.push("no throw");
        } catch (e) {
            seen.push((e as Error).constructor.name);
        }
        return undefined;
    },
};
console.log(Object.getPrototypeOf(Reflect.construct(Intl.Segmenter, ["en", options], Custom)) === Custom.prototype, seen.join());

// After super() a subclass's receiver is no construct of the parent either.
for (const name of ["Collator", "Segmenter", "PluralRules"]) {
    const Base = (Intl as any)[name];
    const Derived = class extends Base {
        again: string;
        constructor(...args: any[]) {
            super(...args);
            try {
                this.again = String(Object.getPrototypeOf(Base.call(this, "en")) === Base.prototype);
            } catch (e) {
                this.again = (e as Error).constructor.name;
            }
        }
    };
    const made: any = new Derived("en");
    console.log(name, Object.getPrototypeOf(made) === Derived.prototype, made.again);
}

// Intl.DisplayNames is [[Construct]]-only too, and checks new.target before its options.
for (const call of [
    () => (Intl as any).DisplayNames(["en"], { type: "region" }),
    () => (Intl as any).DisplayNames.call(new Outer(), ["en"]),
]) {
    try {
        call();
        console.log("DisplayNames no throw");
    } catch (e) {
        console.log((e as Error).constructor.name + ": " + (e as Error).message);
    }
}
console.log(Object.getPrototypeOf(new Intl.DisplayNames(["en"], { type: "region" })) === Intl.DisplayNames.prototype);
