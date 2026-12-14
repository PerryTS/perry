// Regression: net.BlockList.addSubnet must unbox its numeric `prefix` argument.
import { BlockList } from "net";
const b: any = new BlockList();
b.addSubnet("10.0.0.0", 24, "ipv4");
console.log("in:", b.check("10.0.0.200", "ipv4"));    // inside /24
console.log("out:", b.check("10.0.1.5", "ipv4"));     // outside /24
