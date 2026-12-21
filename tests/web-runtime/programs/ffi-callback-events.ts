declare function host_button(label: string, onClick: () => void): void;
declare function host_later(ms: number, fn: () => void): void;

// Called from the page's event loop, after the program's own entry returned.
let clicks = 0;
host_button("press", () => {
    clicks++;
    console.log("clicked " + clicks);
    Promise.resolve().then(() => console.log("microtask " + clicks));
    setTimeout(() => console.log("timer " + clicks), 5);
});
host_later(5, () => console.log("later"));
