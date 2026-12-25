**A debug build bounds the whole-program analysis.** `perry compile --debug` (and `perry dev`) stops the analysis at a
fixed work budget of 80 million units and compiles the program without it, so a debug build of a very large program
finishes. One line says so, and the next builds skip the attempt until the program's modules, imports, exports or
declarations change. Most programs stay far below the budget and are compiled as before. `--facts`, `--facts-budget`,
`PERRY_FACTS_MODE` and `PERRY_FACTS_MAX_WORK` win over it. Normal builds are unchanged.
