// A store on process.env runs no setter of its prototype.
const ran: string[] = [];
const env: any = process.env;
const names = ["INH_A", "INH_B", "INH_C"];
const proto: any = {};
for (const k of names) Object.defineProperty(proto, k, { set(v) { ran.push(k + "=" + v); }, get() { return "inherited"; }, configurable: true });
Object.setPrototypeOf(env, proto);
function put(o: any, k: string, v: any) { o[k] = v; }
const show = (label: string, k: string) => console.log(label, env[k], Object.hasOwn(env, k), Object.keys(env).includes(k), ran.splice(0).join());
env.INH_A = "a"; show("named", names[0]);
put(env, names[1], "a"); put(env, names[1], "b"); show("keyed", names[1]);
Object.defineProperty(env, names[2], { value: "a", writable: true, enumerable: true, configurable: true }); show("define", names[2]);
for (const k of names) delete env[k];
console.log(names.some((k) => Object.hasOwn(env, k)));
