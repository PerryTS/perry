import { isIP, isIPv4, isIPv6 } from "node:net";
console.log(isIP("10.0.0.1"), isIP("::1"), isIP("nope"));
console.log(isIPv4("10.0.0.1"), isIPv6("::1"), isIPv4("::1"));
console.log(isIP({ toString() { return "10.0.0.1"; } }));
