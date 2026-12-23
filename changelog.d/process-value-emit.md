fix(wpfacts): `emit` on the process object reached as a value brings its arguments to the listeners

`const p = process as any; p.on("again", (k) => { if (k) c += k; }); p.emit("again", 7)` ran the listener as if it got no argument: the realm did not declare the `emit` the process object answers. `process.emit` is now declared beside `on`, `once` and `off` (`"emit" in process` is `true`, as in Node), and a computed key on an emitter (`emitter[name]("event", value)`) counts as each emitter method it can spell.
