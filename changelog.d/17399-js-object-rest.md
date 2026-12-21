The JS backend's object rest (`const {a, ...r} = o`) no longer erases the
module emitted before it, and its destructuring is valid for two or more
excluded keys, keys that are not identifiers, and no excluded keys at all.
