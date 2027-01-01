// family_reach: a typed array is born and a method of it is called by name.
// Under PERRY_FACTS_SABOTAGE=famreach:byte_dispatch only the methods by name
// are said to be never used. They serve every byte cell, so the birth itself
// reports ("family"), and without the witnesses it aborts.
const a: any = [new Uint8Array([3, 1, 2])];
console.log(a[0]["so" + "rt"]().join("-"));
