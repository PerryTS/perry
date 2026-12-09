const set = new Set([1, 2]);
const proto = Object.getPrototypeOf(set);
const d = Object.getOwnPropertyDescriptor(proto, 'difference');
console.log('own', Object.hasOwn(proto, 'difference'), 'descriptor', typeof d, 'get', typeof set.difference);
const key = 'difference';
const f = Reflect.get(set, key);
console.log('reflected', typeof f, f === set[key]);
if (typeof f === 'function') console.log('extracted', Reflect.apply(f, set, [new Set([2])]).has(1));
console.log('direct', set.difference(new Set([2])).has(1));
