// The load names no module in the source, so the program must link the members
// of every builtin whose name it holds, and the streams of `process`.
const load = (name) => import.meta.require(['node', name].join(':'));
const check = (name, holds) => {
  if (!holds(load(name))) throw new Error(`node:${name} came without its members`);
};
check('crypto', (crypto) => crypto.randomUUID().length === 36);
check('tty', (tty) => tty.isatty(99) === false);
check('process', (process) => process.stderr.fd === 2);
console.log('PASS: first-class import.meta.require of a computed name');
