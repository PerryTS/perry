const proto = { toJSON(key: string) { return "J" + key; } };
const empty: any = Object.create(proto);
const own: any = Object.create(proto);
own.a = 1;
console.log(JSON.stringify(empty), JSON.stringify({ empty }), JSON.stringify([own, empty, {}]));
console.log(JSON.stringify([[empty], { list: [empty] }]), JSON.stringify([empty], null, 1));
const linked: any = {};
Object.setPrototypeOf(linked, Object.create(proto));
console.log(JSON.stringify([linked, Object.create({}), Object.create(null)]));
const getter = Object.create({ get toJSON() { return () => undefined; } });
console.log(JSON.stringify([getter, getter]), JSON.stringify({ getter }));

(Object.prototype as any).toJSON = function () { return "P"; };
console.log(JSON.stringify([{}, {}]), JSON.stringify([Object.create(null)]));
delete (Object.prototype as any).toJSON;
console.log(JSON.stringify([{}, {}]));
