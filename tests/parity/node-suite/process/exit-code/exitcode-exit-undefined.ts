// A given code is assigned to process.exitCode, also undefined (node rc=0).
process.exitCode = 3;
process.on("exit", (code) => console.log(code, process.exitCode));
process.exit(undefined);
