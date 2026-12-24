// A pod parameter is a copy: a store into it leaves the caller's value.
import { u32, type pod } from "perry/native";
type Flags = pod<{ flags: u32 }>;
const a: Flags = { flags: u32(7) };
function store(v: Flags): number {
  v.flags = u32(99);
  return v.flags;
}
console.log(store(a), a.flags);
