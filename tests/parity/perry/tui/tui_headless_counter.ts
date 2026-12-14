// parity-env: PERRY_TUI_HEADLESS=16x3 PERRY_TUI_INPUT=++-+\e[Aq
import { Box, Text, useState, useInput, run, exit } from "perry/tui";

run(() => {
    const [n, setN] = useState(0);
    useInput((s: string) => {
        if (s === "+") setN(n + 1);
        if (s === "-") setN(n - 1);
        if (s === "\x1b[A") setN(n * 10);
        if (s === "q") exit();
    });
    return Box([Text("count: " + n), Text("你好 ok")]);
});
