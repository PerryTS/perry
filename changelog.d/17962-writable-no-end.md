fix(stream): `end()` on a stream without a readable side no longer emits `'end'`. A Writable emits `'finish'`, as in Node.
