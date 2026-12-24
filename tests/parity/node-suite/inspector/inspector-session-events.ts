// The notifications `session.post` has delivered reach the listeners of the
// session.
import inspector from "node:inspector";

const session: any = new inspector.Session();
session.connect();
session.on("Runtime.executionContextCreated", (m: any) => {
  console.log("named", m ? m.method : "nothing");
});
session.on("inspectorNotification", (m: any) => {
  if (m && m.method === "Runtime.executionContextCreated") console.log("any", typeof m.params);
});
session.post("Runtime.enable", (err: any, result: any) => {
  console.log("callback", err, typeof result);
});
session.disconnect();
