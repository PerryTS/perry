// The environment holds C strings: a value ends at its first NUL.
process.env.PERRY_NUL = "before\0after";
console.log(JSON.stringify(process.env.PERRY_NUL), "PERRY_NUL" in process.env);
const alias = process.env;
alias.PERRY_NUL = "\0";
console.log(JSON.stringify(process.env.PERRY_NUL), JSON.stringify(alias.PERRY_NUL));
Object.assign(process.env, { PERRY_NUL: "日圓\0" });
console.log(JSON.stringify({ ...process.env }.PERRY_NUL));
delete process.env.PERRY_NUL;
console.log(process.env.PERRY_NUL);
