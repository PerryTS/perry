import { keychainGet, keychainSave, preferencesGet, preferencesSet } from "perry/system";

const big = "x".repeat(11 * 1024 * 1024);
let threw = "";
try { keychainSave("big", big); } catch (error) { threw = (error as Error).name; }
console.log(`keychain threw=[${threw}] stored=[${keychainGet("big")}]`);
try { preferencesSet("big", big); } catch (error) { console.log((error as Error).name); }
try { localStorage.setItem("big", big); } catch (error) { console.log((error as Error).name); }
preferencesSet("after", "1");
console.log(`after=${preferencesGet("after")} length=${localStorage.length}`);
