// A decorator can be an arrow in a `const`, called or not (#17143).
const factory = (label: string) => (target: any) => { console.log("factory", label, target.name); };
const plain = (target: any) => { console.log("plain", target.name); };
@factory("a") class Made {}
@plain class Plain {}
console.log(Made.name, Plain.name);
