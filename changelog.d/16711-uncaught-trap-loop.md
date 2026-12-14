Timers, frame callbacks, `fs.watch` listeners and child-process events share
one uncaught-exception trap loop instead of four copies. No behavior change.
