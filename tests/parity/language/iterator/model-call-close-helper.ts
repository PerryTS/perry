function* values() {
    try { yield 1; yield 2; } finally { console.log("closed"); }
}
for (const x of values().take(1)) console.log(x);
