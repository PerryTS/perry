`for await` heads lower through the same `for_head` binding path as `for…of`
and `for…in`: assignment patterns with member targets (`for await ([o.x] of
it)`, `for await ({ a: o.x } of it)`, `for await (o.x of it)`), empty
patterns (`[]`, `{}`) and nested declaration patterns compile instead of
failing with `Unsupported for-await-of binding pattern`. The iterator is
still marked active only after `IteratorValue` is read and before the
binding runs, so a throwing destructure closes it, and a declaration
array pattern (`for await (const [a] of it)`) still takes only the steps it
needs from the value's iterator instead of draining it first (#15043).
