// A rule of one family holds for the IPv4-mapped addresses of the other.
import net from "node:net";

const check = (label: string, fill: (list: any) => void, ...addresses: string[]) => {
  const list: any = new net.BlockList();
  fill(list);
  const found = addresses.map((it) => `${it}=${list.check(it, net.isIPv6(it) ? "ipv6" : "ipv4")}`);
  console.log(label, list.rules.join(), found.join(" "));
};
check("address", (it) => it.addAddress("1.2.3.4"), "1.2.3.4", "::ffff:1.2.3.4", "::ffff:102:304", "::1.2.3.4");
check("mapped address", (it) => it.addAddress("::ffff:1.2.3.4", "ipv6"), "1.2.3.4", "1.2.3.5");
check("subnet", (it) => it.addSubnet("1.2.3.0", 24), "::ffff:1.2.3.9", "::ffff:1.2.4.9", "::1");
check("every IPv4", (it) => it.addSubnet("0.0.0.0", 0), "9.9.9.9", "::ffff:9.9.9.9", "::1");
check("every IPv6", (it) => it.addSubnet("::", 0, "ipv6"), "9.9.9.9", "::1");
check("mapped subnet", (it) => it.addSubnet("::ffff:1.2.3.0", 120, "ipv6"), "1.2.3.9", "1.2.4.9");
check("range", (it) => it.addRange("1.2.3.4", "1.2.3.9"), "::ffff:1.2.3.5", "::ffff:1.2.3.10", "::1");
check("IPv6 range", (it) => it.addRange("::1", "2001:db8::", "ipv6"), "1.2.3.4", "::ffff:1.2.3.4");
check("half mapped range", (it) => it.addRange("::ffff:1.2.3.4", "2001::", "ipv6"), "1.2.3.4");
check("zone", (it) => it.addAddress("fe80::1", "ipv6"), "fe80::1%1", "fe80::2%1");
check("zone of a rule", (it) => it.addAddress("fe80::1%1", "ipv6"), "fe80::1", "fe80::1%2");
check("zone of a range", (it) => it.addRange("fe80::1%1", "fe80::4", "ipv6"), "fe80::3");
check("zone of a subnet", (it) => it.addSubnet("fe80::%1", 64, "ipv6"), "fe80::3", "fe81::3");
console.log(new net.SocketAddress({ address: "fe80::1%1", family: "ipv6" }).address);

const list: any = new net.BlockList();
list.addAddress("1.2.3.4");
console.log(
  list.check("1.2.3.4", "IPv4"),
  list.check("1.2.3.4", "ipv6"),
  list.check("::ffff:1.2.3.4"),
  list.check("::ffff:1.2.3.4", "other"),
  list.check("nothing"),
);
const copy: any = new net.BlockList();
copy.fromJSON(["Address: IPv6 ::ffff:1.2.3.4", "Subnet: IPv6 ::ffff:5.6.0.0/112", "Range: IPv6 ::ffff:7.0.0.1-::ffff:7.0.0.9"]);
console.log(JSON.stringify(copy), ["1.2.3.4", "5.6.7.8", "7.0.0.5", "8.8.8.8"].map((it) => copy.check(it)).join());
for (const wrong of [
  () => list.addRange("1.2.3.9", "1.2.3.4"),
  () => list.addAddress("::1"),
  () => list.addSubnet("::1", 8),
  () => list.addAddress("1.2.3.4", "ipv6"),
  () => list.addAddress("1.2.3.4%1"),
]) {
  try {
    wrong();
    console.log("no error");
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
}
