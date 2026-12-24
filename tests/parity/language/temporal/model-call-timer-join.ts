function show(t?: any) { if (t !== undefined) console.log(String(t.Instant.fromEpochMilliseconds(0))); else console.log('omitted') }
show(Temporal);
setTimeout(show, 1);
