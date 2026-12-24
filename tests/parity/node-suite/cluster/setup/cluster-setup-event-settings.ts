// `cluster.setupPrimary` reports the merged settings to the `setup` listeners.
import cluster from "node:cluster";

const c = cluster as any;
c.on("setup", (settings: any) => {
  console.log("setup", settings ? settings.silent : "nothing");
});
c.setupPrimary({ silent: true });
