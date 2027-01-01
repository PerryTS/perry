# WeakMap and WeakSet storage

How a `WeakMap` finds its entries, and how the collector keeps a value only while its key is alive.
Read this before you change `crates/perry-runtime/src/weakref/storage.rs` or
`crates/perry-runtime/src/gc/ephemeron.rs`.

## Who owns the storage

The collection owns one cell of type `GC_TYPE_WEAK_STORAGE`, reached through
`ObjectMeta.native_state`. An empty collection has none. There is no table by owner address, and no
cache of the last key outside the cell. An owner that dies releases everything by ordinary
reachability.

The cell holds:

- the pairs of key and value, which are the only copy;
- open-addressed buckets with **offsets** of pairs, twice as many as pairs. No bucket holds bits of
  a key;
- for each pair, the offset of its bucket, so a delete needs no second search.

A free pair uses its value word as the link to the next free one.

**The brand is on the shape.** The constructor, or `super()`, marks the shape as a real `WeakMap` or
`WeakSet`, and the mark survives changes of the shape. An object that only inherits from
`WeakMap.prototype` does not have it, and a `Proxy` does not get it.

## Lookup

`get`, `has`, `set` and `delete` check the receiver and the key once, probe once, and use the pair
they found. A view of the cell is valid only until something can collect: growing roots the
arguments, allocates, and reads everything again before it publishes the new cell. `has(a)` followed
by `get(a)` is two lookups. A proof does not live from one call to the next.

A key can be any object, or a symbol that is not registered with `Symbol.for`. `set` throws for
other keys, `get` returns `undefined`, and `has` and `delete` return `false`.

## In the collector

- A value is traced only after its key was reached from somewhere else. One value can keep the key
  of another map alive, so the collector repeats this until nothing changes. Tracing values always
  would keep `map.set(key, { key })` alive for ever.
- A young collection reads a pair once, and again only while its key has no mark. In an old table
  that is a large cell it reads only the pairs whose key or value took a store of a young cell, at
  each young collection until that cell is old. The key of every other pair is old, outside the page
  heap or a handle id, and no young collection frees it. An id is given out again only after a full trace released it, and that trace removes
  its pair. A full collection reads every pair.
- A moving collection first repairs the keys and values and then rebuilds the buckets, because a
  bucket depends on the address of its key. It does both before the program continues.
- A collection in steps counts each pair as work, both when it follows values and when it clears
  dead pairs.
- A store keeps the edge from old to young, as in every other object. It does not mark the key or
  the value.

## Checks

The tests are in `crates/perry-runtime/src/weakref/` and `crates/perry-runtime/src/gc/tests/`. A
test of the collector must assert that the collection it needs has run, for example that objects
were copied; a value that nothing collected proves nothing.
