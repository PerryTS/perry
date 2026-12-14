const routes: Record<string, () => Promise<any>> = {
  early: () => import("./route_early.ts"),
  late: () => import("./route_late.ts"),
};
(globalThis as any).openRoute = (name: string) => routes[name]();
