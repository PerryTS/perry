class Inner { m() { return 2; } }
function inner() { return 3; }
export { Inner as Outer, inner as outer };
