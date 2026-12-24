function show(t: any = Temporal) { console.log(String(t.Instant.fromEpochMilliseconds(0))) }
setTimeout(show, 1);
