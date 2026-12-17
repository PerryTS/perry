function show(t: any) { console.log(String(t.Instant.fromEpochMilliseconds(0))) }
setTimeout(show, 1, Temporal);
