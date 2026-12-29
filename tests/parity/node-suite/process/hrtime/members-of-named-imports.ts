// The members of a function of node:process, however a program gets the function.
import { hrtime, hrtime as clock, memoryUsage, memoryUsage as usage, nextTick } from "node:process";
import { hrtime as bare } from "process";
import proc from "node:process";
import * as ns from "node:process";
const kind = (name: string, f: () => unknown) => {
  try {
    console.log(name, typeof f());
  } catch (e: any) {
    console.log(name, e instanceof TypeError, e.message);
  }
};
kind("named", () => hrtime.bigint());
kind("alias", () => clock.bigint());
kind("no prefix", () => bare.bigint());
kind("cast", () => (hrtime as any).bigint());
kind("computed", () => (hrtime as any)["big" + "int"]());
kind("default import", () => proc.hrtime.bigint());
kind("namespace", () => ns.hrtime.bigint());
kind("global", () => process.hrtime.bigint());
const { hrtime: fromGlobal } = process;
kind("from the global", () => fromGlobal.bigint());
const { bigint } = hrtime;
kind("bigint alone", () => bigint());
console.log(hrtime.bigint() <= clock.bigint(), hrtime().length);

kind("rss", () => memoryUsage.rss());
kind("rss alias", () => usage.rss());
kind("rss computed", () => (memoryUsage as any)["r" + "ss"]());
const { rss } = memoryUsage;
kind("rss alone", () => rss());
console.log(memoryUsage.rss() > 0, typeof memoryUsage().rss);

const own = (hrtime: { bigint(): string }) => hrtime.bigint();
console.log(own({ bigint: () => "a parameter" }));
kind("missing", () => (nextTick as any).missing());
