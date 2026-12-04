// path.resolve reads its arguments from the last to the first and stops at the
// one that makes the path absolute: an argument before it is never read, so it
// is not validated, and on win32 one on another drive is skipped without
// disturbing the ones before it.
import path, { posix, resolve, win32 } from "node:path";

const t = (label: string, f: () => unknown) => {
  try {
    console.log(label, JSON.stringify(f()));
  } catch (e: any) {
    console.log(label, e?.name, e?.code, e?.message);
  }
};
const bad: any = undefined;
const dynPosix: any = posix;
const dynWin32: any = win32;
const cwd = process.cwd();
const winCwd = cwd.replace(/\//g, "\\");

// An unread argument is not validated.
t("skip bad", () => path.resolve(bad, "/b"));
t("skip bad, then relative", () => path.resolve(bad, "/b", "c"));
t("skip bad named", () => resolve(bad, "/b", "c"));
t("skip bad posix", () => path.posix.resolve(1 as any, "/b", "..", "c"));
t("skip bad spread", () => resolve(...[bad, "/b", "c"]));
t("skip bad value", () => dynPosix.resolve(bad, "/b", "c"));
t("skip bad computed", () => (path as any)["resolve"](bad, "/b", "c"));
// The argument that fails is named by its index.
t("bad only", () => path.resolve(bad));
t("bad last", () => path.resolve("/a", bad));
t("bad middle", () => path.resolve("/a", bad, "c"));
t("bad first", () => path.resolve(1 as any, "x"));
t("bad spread", () => resolve(...["/a", null as any, "c"]));
t("bad value", () => dynPosix.resolve("/a", {}, "c"));
t("two bad", () => path.resolve(1 as any, true as any, "c"));

t("empty", () => path.resolve("", "") === cwd);
t("none", () => path.resolve() === cwd);
t("empty then root", () => path.resolve("", "", "/b"));
t("dots", () => path.resolve("a", "", "..", "./b/") === `${cwd}/b`);
t("above root", () => path.resolve("/a", "../..", "..", "b"));
t("relative dots", () => path.posix.resolve("..", "..", "x") === path.resolve("../../x"));
t("lone surrogate", () => path.resolve("/a", "\ud800", "..", "\ud801x") === "/a/\ud801x");
t("long", () => path.resolve("/" + "a".repeat(400), "b".repeat(400), "..").length);

// Effects of the arguments still run left to right, once each.
const order: string[] = [];
const arg = (s: string) => (order.push(s), s);
t("order", () => path.resolve(arg("/a"), arg("b"), arg("/c"), arg("d")));
t("order nested", () => path.resolve(path.resolve(arg("/x"), arg("y")), arg("z")));
console.log(order.join(" "));

// win32: an argument on another device is skipped.
for (const args of [
  ["C:\\a", "D:b", "C:c"],
  ["C:\\a", "D:\\b", "c:c"],
  ["C:\\a", "D:\\b", "\\c"],
  ["C:\\a", "D:", "C:"],
  ["C:\\a\\b", "D:\\x", "C:..\\c"],
  ["c:/blah\\blah", "d:/games", "c:../a"],
  ["C:\\a", "\\b", "c:d"],
  ["C:\\a", "\\\\srv\\share", "\\c"],
  ["C:\\a", "\\\\srv\\share\\x", "C:y"],
  ["\\\\srv\\share", "a", "..", "b"],
  ["//srv//share//", "x"],
  ["//srv/share", "///a"],
  ["C:\\a", "//only"],
  ["C:\\a", "//?/d", "x"],
  ["\\\\?\\C:\\x", "..", "y"],
  ["C:\\a", "\\\\.\\PHYS", "b"],
  ["C:/", "//server/share", "..", "relative"],
  ["c:/ignore", "d:\\a/b\\c/d", "\\e.exe"],
  ["D:\\x", "\\a", "", "b"],
  ["C:", "\\a"],
]) {
  t(JSON.stringify(args), () => [dynWin32.resolve(...args), win32.resolve(...args)]);
}
t("literal drives", () => path.win32.resolve("C:\\a", "D:b", "C:c"));
t("literal case", () => path.win32.resolve("C:\\a", "\\b", "c:d"));
t("drive cwd", () => path.win32.resolve("Z:", "b") === `Z:${winCwd}\\b`);
t("drive cwd skipping", () => path.win32.resolve("C:a", "D:\\b", "C:c") === `C:${winCwd}\\a\\c`);
t("no device", () => path.win32.resolve("a", "..") === winCwd);
t("win32 none", () => path.win32.resolve() === winCwd);
t("win32 skip bad", () => path.win32.resolve(bad, "C:\\a"));
t("win32 skip bad value", () => dynWin32.resolve(bad, "C:\\a", "b"));
// A rooted path without a device still needs one, so the search goes on.
t("win32 bad", () => path.win32.resolve(bad, "\\a"));
