// A listener whose event name is known only at run time, registered through
// an optional member.
const name: any = ["uncaught", "Exception"].join("");
process?.on(name, (error: any) => console.log("listener", error.message));
throw new Error("top");
