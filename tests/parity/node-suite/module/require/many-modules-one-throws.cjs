// `require.cache` holds more modules than an object keeps inline. One body
// throws: its key leaves, the keys behind it keep their value and their
// order, and the module that runs again is the last key.
const path = require('node:path');

const keys = () => Object.keys(require.cache).map((k) => path.basename(k, '.cjs')).join();
const bad = () => {
  try {
    return JSON.stringify(require('./fixtures/many/bad.cjs'));
  } catch (error) {
    return error.message;
  }
};
const last = () => require('./fixtures/many/last.cjs').last;
const rest = () => {
  let sum = 0;
  sum += require('./fixtures/many/m01.cjs').n;
  sum += require('./fixtures/many/m02.cjs').n;
  sum += require('./fixtures/many/m03.cjs').n;
  sum += require('./fixtures/many/m04.cjs').n;
  sum += require('./fixtures/many/m05.cjs').n;
  sum += require('./fixtures/many/m06.cjs').n;
  sum += require('./fixtures/many/m07.cjs').n;
  sum += require('./fixtures/many/m08.cjs').n;
  sum += require('./fixtures/many/m09.cjs').n;
  sum += require('./fixtures/many/m10.cjs').n;
  sum += require('./fixtures/many/m11.cjs').n;
  sum += require('./fixtures/many/m12.cjs').n;
  sum += require('./fixtures/many/m13.cjs').n;
  sum += require('./fixtures/many/m14.cjs').n;
  sum += require('./fixtures/many/m15.cjs').n;
  sum += require('./fixtures/many/m16.cjs').n;
  return sum;
};

console.log(rest(), keys());
console.log(bad(), keys());
console.log(last(), rest(), keys());
console.log(bad(), last(), rest(), keys());
console.log(bad(), last(), rest(), keys());
const at = (name) => Object.keys(require.cache).find((k) => path.basename(k, '.cjs') === name);
for (const name of ['m03', 'last', 'bad']) {
  const exports = require.cache[at(name)].exports;
  delete require.cache[at(name)];
  console.log(name, at(name), keys());
  console.log(bad(), last(), rest(), keys(), require.cache[at(name)].exports === exports);
}
let hot = 0;
for (let i = 0; i < 1000; i++) hot += last().length + rest();
console.log(hot, module.children.length);
