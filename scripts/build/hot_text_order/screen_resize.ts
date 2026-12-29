// A full-screen program: it measures the terminal, draws a bordered layout
// with colours and wide-character-aware padding, redraws on every resize and
// on a timer, and leaves the alternate screen when the input ends.
const out = process.stdout;
const ESC = "\x1b[";
const colors = [31, 32, 33, 34, 35, 36];
let frames = 0;
let width = 80;
let height = 24;

function charWidth(cp: number): number {
  if (cp === 0 || cp < 32 || (cp >= 0x7f && cp < 0xa0)) return 0;
  if (cp >= 0x300 && cp <= 0x36f) return 0;
  if ((cp >= 0x1100 && cp <= 0x115f) || (cp >= 0x2e80 && cp <= 0xa4cf) ||
      (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff) ||
      (cp >= 0xff00 && cp <= 0xff60) || (cp >= 0x1f300 && cp <= 0x1faff)) return 2;
  return 1;
}

function stringWidth(s: string): number {
  const plain = s.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "");
  let w = 0;
  for (const ch of plain) w += charWidth(ch.codePointAt(0) ?? 0);
  return w;
}

function fit(s: string, n: number): string {
  let w = 0;
  let r = "";
  for (const ch of s) {
    const cw = charWidth(ch.codePointAt(0) ?? 0);
    if (w + cw > n) break;
    r += ch;
    w += cw;
  }
  return r + " ".repeat(Math.max(0, n - w));
}

function measure(): void {
  width = out.columns || Number(process.env.COLUMNS) || 80;
  height = out.rows || Number(process.env.LINES) || 24;
}

function frame(): string {
  frames++;
  const inner = Math.max(10, width - 2);
  const lines: string[] = [];
  lines.push("┌" + "─".repeat(inner) + "┐");
  const title = ` frame ${frames}  ${width}x${height}  日本語 `;
  lines.push("│" + ESC + "1;" + colors[frames % colors.length] + "m" + fit(title, inner) + ESC + "0m│");
  for (let i = 0; i < Math.min(height - 4, 8); i++) {
    const bar = "#".repeat(Math.floor(((i + frames) % 10) * inner / 12));
    lines.push("│" + fit(`row ${i} ${bar}`, inner) + "│");
  }
  lines.push("└" + "─".repeat(inner) + "┘");
  return lines.join("\n");
}

function draw(): void {
  measure();
  out.write(ESC + "H" + frame() + ESC + "J");
}

function leave(): void {
  clearInterval(tick);
  clearTimeout(guard);
  out.off("resize", draw);
  out.write(ESC + "?1049l" + ESC + "?25h");
  console.log(`frames ${frames} last width ${stringWidth("a日b")} ${width}x${height}`);
  process.stdin.pause();
}

out.write(ESC + "?1049h" + ESC + "?25l" + ESC + "2J");
if (out.isTTY && out.hasColors) out.hasColors();
if (out.isTTY && out.getColorDepth) out.getColorDepth();
draw();
out.on("resize", draw);
process.on("SIGWINCH", draw);
const tick = setInterval(draw, 40);
process.stdin.resume();
process.stdin.on("data", () => draw());
process.stdin.on("end", leave);
const guard = setTimeout(leave, 4000);
