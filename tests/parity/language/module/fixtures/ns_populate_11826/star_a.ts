// Re-exports star_x's namespace; its dependency star_b evaluates first.
import "./star_b.ts";
export * as X from "./star_x.ts";
export const A = 1;
