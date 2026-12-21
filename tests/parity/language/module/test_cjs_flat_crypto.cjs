// Both modules are eligible for flat CommonJS emission. Feed the previous
// digest into each hash so the chain consumes a dynamic string.
const hashes = require('./fixtures/cjs_flat/crypto.cjs');
console.log(hashes.repeatHash(hashes.seed, 10000));
