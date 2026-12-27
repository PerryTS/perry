globalThis.wrapConfig = 'set';
const seen = require('./order_dep.cjs');
const again = require('./order_dep.cjs');
class Unrelated {}
class Again { static one() { return again.one } }
class Reader { static config = globalThis.wrapConfig; static { globalThis.wrapBlock = seen.one } read() { return seen.config } }
class Alias { read() { return seen.one } }
Object.defineProperty(exports, 'getter', { get() { return again.config } });
exports.make = () => [new Reader().read(), Reader.config, globalThis.wrapBlock, new Alias().read(), typeof Unrelated, Again.one(), exports.getter];
