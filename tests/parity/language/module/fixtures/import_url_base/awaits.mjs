console.log("awaits starts");
export const value = await new Promise((resolve) => setTimeout(resolve, 5, "ready"));
console.log("awaits ends");
