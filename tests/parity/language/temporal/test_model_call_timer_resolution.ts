async function run() {
    const t = await new Promise<any>(resolve => setTimeout(resolve, 1, Temporal));
    console.log(String(t.Instant.fromEpochMilliseconds(0)));
}
run();
