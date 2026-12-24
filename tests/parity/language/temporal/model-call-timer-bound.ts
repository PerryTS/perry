function show(t: any) { console.log(String(t.Instant.fromEpochMilliseconds(0))) }
setImmediate(show.bind(null, Temporal));
