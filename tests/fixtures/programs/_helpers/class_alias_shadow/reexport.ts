class Thing { t = 1; name(): string { return "reexport.Thing"; } }
export { Thing as Widget };
