// The wheel, onPointerDelta and drag capture on macOS, driven by post.c (see run.sh).
// It prints one line per callback and quits after a few seconds.
// With --lock it also locks the pointer: a manual check, because a lock hides and holds the
// real cursor of the machine (move the mouse, then press Cmd-Tab to see onPointerLockLost).
import {
  App, VStack, Text, onPointerDelta, onPointerLockLost, unlockPointer, widgetLockPointer,
  widgetSetOnMouseDown, widgetSetOnMouseMove, widgetSetOnMouseUp, widgetSetOnWheel,
} from "perry/ui";

const lock = process.argv.includes("--lock");
const area = VStack(0, [Text("pointer test")]);
const r = (v: number): number => Math.round(v * 100) / 100;
// the window's size, which the area fills
const W = 400, H = 300;
const outside = (x: number, y: number): boolean => x < 0 || y < 0 || x > W || y > H;

widgetSetOnWheel(area, (dx, dy, x, y) => {
  console.log(`wheel ${r(dx)} ${r(dy)} ${outside(x, y) ? "outside" : "inside"}`);
});
widgetSetOnMouseDown(area, (e) => console.log(`down ${e.button}`));
widgetSetOnMouseMove(area, (e) => {
  if (outside(e.x, e.y)) console.log("move outside");
});
widgetSetOnMouseUp(area, (e) => console.log(`up ${outside(e.x, e.y) ? "outside" : "inside"}`));
onPointerDelta((dx, dy) => console.log(`delta ${r(dx)} ${r(dy)}`));
onPointerLockLost(() => console.log("lock lost"));

console.log(`ready ${process.pid}`);
if (lock) setTimeout(() => console.log(`lock ${widgetLockPointer(area)}`), 1500);
setTimeout(() => {
  if (lock) unlockPointer();
  console.log("done");
  process.exit(0);
}, lock ? 15000 : 4000);

App({ title: "pointer test", width: W, height: H, body: area });
