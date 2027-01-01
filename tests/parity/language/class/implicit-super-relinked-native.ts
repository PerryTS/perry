// A class without a constructor runs, at `new`, what its [[Prototype]] holds
// at that moment (ECMA-262 15.7.14, 10.2.2), also when its `extends` names a
// constructor of a node module.
import { EventEmitter } from 'node:events';
import { Readable } from 'node:stream';
class Other { args: any; constructor(...args: any[]) { this.args = args.join(','); } }

class Bus extends EventEmitter {}
class Logged extends Bus {}
const before: any = new Logged();
let got = '';
before.on('x', (v: number) => { got = 'got:' + v; });
before.emit('x', 5);
console.log('before', got, before.args, before instanceof EventEmitter);
Object.setPrototypeOf(Bus, Other);
const direct: any = new Bus();
console.log('direct', JSON.stringify(direct.args), Object.hasOwn(direct, '_events'));
const derived: any = new Logged(42, 43);
console.log('derived', derived.args, Object.hasOwn(derived, '_events'));

function plain(this: any, v: number) { this.args = v + 1; }
class ToFunction extends EventEmitter {}
Object.setPrototypeOf(ToFunction, plain);
console.log('function', (new (ToFunction as any)(1)).args);

class Keyed extends EventEmitter {}
(Keyed as any).__proto__ = Other;
console.log('proto key', (new (Keyed as any)('k')).args);

class Returned { constructor() { return { args: 'own object' } as any; } }
class WithField extends EventEmitter { field = 7; }
Object.setPrototypeOf(WithField, Returned);
const returned: any = new WithField();
console.log('returned', returned.args, returned.field, returned instanceof WithField);

class Failed extends Error {}
Object.setPrototypeOf(Failed, Other);
console.log('error', (new (Failed as any)('m')).args);
class Source extends Readable {}
Object.setPrototypeOf(Source, Other);
console.log('readable', (new (Source as any)('r')).args);

class Untouched extends EventEmitter { n = 1; }
const u = new Untouched();
u.once('y', () => { u.n++; });
u.emit('y'); u.emit('y');
console.log('untouched', u.n, u.listenerCount('y'));
