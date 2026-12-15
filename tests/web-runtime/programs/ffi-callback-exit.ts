declare function host_mode(): string;
declare function host_try(fn: () => void): void;
declare function host_later(fn: () => unknown): void;

// The page swallows what its call throws; the program still ends there.
const mode = host_mode();
if (mode === "nested") {
    host_try(() => process.exit(3));
    console.log("still running");
} else if (mode === "result") {
    host_later(() => ({ toJSON() { process.exit(8); } }));
    setTimeout(() => console.log("still running"), 1000);
} else if (mode === "waiting") {
    setTimeout(() => console.log("still running"), 1000);
    host_later(() => process.exit(4));
    await new Promise(() => {});
} else {
    // The status when the page never calls.
    process.exitCode = 7;
    host_later(() => process.exit(5));
}
