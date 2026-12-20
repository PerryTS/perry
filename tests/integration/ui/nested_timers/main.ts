import { App, Text, VStack } from "perry/ui";
import { runTimers } from "../../../parity/node-suite/timers/fixtures/nested-turn.ts";

runTimers(() => {
  App({ title: "Nested timers", width: 200, height: 100, body: VStack(0, [Text("t")]) });
  // Only the nested timers may end the program.
  process.exit(1);
});
