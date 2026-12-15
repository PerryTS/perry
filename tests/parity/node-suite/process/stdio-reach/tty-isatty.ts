// K-B1: importing tty hands out stdio streams: linked.
import tty from "tty";
console.log(tty.isatty(1), tty.isatty(0));
process.stdout.write("tty done\n");
