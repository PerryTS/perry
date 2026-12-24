// A rejection made while the entry waits is reported in that turn, not when the
// module ends.
process.on("unhandledRejection", (error: any) => console.log("rejected", error.message));
await new Promise((resolve) => setTimeout(resolve, 5));
Promise.reject(new Error("a"));
await new Promise((resolve) => setTimeout(resolve, 30));
console.log("later");
