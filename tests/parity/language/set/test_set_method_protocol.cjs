const names = ['union', 'intersection', 'difference', 'symmetricDifference',
               'isSubsetOf', 'isSupersetOf', 'isDisjointFrom'];

function exercise(name, size, keys, extracted) {
  const events = [];
  const receiver = new Set([1, 2]);
  const other = {
    get size() {
      events.push('size');
      return { valueOf() { events.push('number'); return size; } };
    },
    get has() {
      events.push('has');
      return function (v) {
        events.push('has(' + v + ')=' + (this === other));
        return v === 2;
      };
    },
    get keys() {
      events.push('keys');
      return function () {
        events.push('keys()=' + (this === other));
        let index = 0;
        const iterator = {
          get next() {
            events.push('get next');
            return function () {
              events.push('next=' + (this === iterator));
              const done = index === keys.length;
              return {
                get done() { events.push('done'); return done; },
                get value() { events.push('value'); return keys[index++]; },
              };
            };
          },
          return() { events.push('close'); return {}; },
        };
        return iterator;
      };
    },
  };
  const method = receiver[name];
  const result = extracted ? Reflect.apply(method, receiver, [other]) : receiver[name](other);
  console.log(name, size, extracted, typeof result === 'boolean' ? result : [...result].join(','),
              events.join('/'));
}

for (const name of names) {
  const d = Object.getOwnPropertyDescriptor(Set.prototype, name);
  console.log(name, d.value.name, d.value.length, d.writable, d.enumerable, d.configurable,
              d.value === new Set()[name]);
  for (const extracted of [false, true]) {
    exercise(name, 4, [3, 2, 2], extracted);
    exercise(name, 1, [2, 2, 3], extracted);
  }
  for (const invalid of [null, {}, {size: -1}, {size: 1, has: {}, keys() {}},
                          {size: 1, has() {}, keys: {}}, {size: 1n}]) {
    try { new Set()[name](invalid); console.log('accepted'); }
    catch (error) { console.log(name, error.name); }
  }
  const observable = { get size() { throw new Error('size before brand'); } };
  try { d.value.call({}, observable); } catch (error) { console.log(name, 'brand', error.name); }
}
