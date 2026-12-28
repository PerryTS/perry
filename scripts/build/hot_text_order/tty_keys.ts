// A raw-mode key loop: the terminal goes to raw mode, key presses are decoded
// into names and modifiers, a one-line editor moves a cursor with ANSI
// sequences, and the program restores the terminal and leaves on Ctrl-D,
// Ctrl-C or the end of the input. Off a terminal it reads the same bytes.
import { emitKeypressEvents } from "node:readline";

type Key = { name?: string; ctrl?: boolean; meta?: boolean; shift?: boolean; sequence?: string };

const out = process.stdout;
const input = process.stdin;
let text = "";
let cursor = 0;
let presses = 0;
const log: string[] = [];

function redraw(): void {
  out.write("\r\x1b[2K" + "> " + text + "\r\x1b[" + (cursor + 2) + "C");
}

function describe(ch: string | undefined, key: Key | undefined): string {
  const parts: string[] = [];
  if (key?.ctrl) parts.push("ctrl");
  if (key?.meta) parts.push("alt");
  if (key?.shift) parts.push("shift");
  parts.push(key?.name ?? JSON.stringify(ch ?? ""));
  return parts.join("+");
}

function finish(code: number): void {
  if (input.isTTY) input.setRawMode(false);
  out.write("\x1b[?25h\n");
  console.log(`keys ${presses} text ${JSON.stringify(text)} last ${log.slice(-3).join(",")}`);
  input.pause();
  process.exitCode = code;
  clearTimeout(guard);
}

emitKeypressEvents(input);
if (input.isTTY) input.setRawMode(true);
input.setEncoding("utf8");
input.resume();
out.write("\x1b[?25l\x1b[?25h");
redraw();

input.on("keypress", (ch: string | undefined, key: Key | undefined) => {
  presses++;
  log.push(describe(ch, key));
  if (key?.ctrl && (key.name === "c" || key.name === "d")) return finish(key.name === "c" ? 130 : 0);
  switch (key?.name) {
    case "left": cursor = Math.max(0, cursor - 1); break;
    case "right": cursor = Math.min(text.length, cursor + 1); break;
    case "home": cursor = 0; break;
    case "end": cursor = text.length; break;
    case "backspace":
      if (cursor > 0) { text = text.slice(0, cursor - 1) + text.slice(cursor); cursor--; }
      break;
    case "delete": text = text.slice(0, cursor) + text.slice(cursor + 1); break;
    case "return": log.push("submit:" + text); text = ""; cursor = 0; break;
    case "up": case "down": case "pageup": case "pagedown": case "escape": case "tab": break;
    default:
      if (ch && !key?.ctrl && !key?.meta && ch >= " ") {
        text = text.slice(0, cursor) + ch + text.slice(cursor);
        cursor += ch.length;
      }
  }
  redraw();
});
input.on("end", () => finish(0));
const guard = setTimeout(() => finish(2), 4000);
