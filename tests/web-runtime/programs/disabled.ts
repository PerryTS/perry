import { App, Button, VStack } from "perry/ui";
App({ title: "Disabled", width: 320, height: 240, body: VStack(8, [
  Button("Disabled", () => { console.log("unexpected"); }, { enabled: false }),
  Button("Report", () => { console.log("reported"); }, { enabled: true }),
]) });
