import * as net from "node:net";

const describe = ({ code, errno, syscall }: NodeJS.ErrnoException) => `${code} ${errno} ${syscall}`;
const listen = (name: string) =>
  new Promise<void>((done) => {
    const server = net.createServer();
    server.on("error", (error) => {
      console.log("listen", name, describe(error), error.message);
      done();
    });
    server.listen(name, () => server.close(() => done()));
  });
const connect = (name: string) =>
  new Promise<void>((done) => {
    net.connect(name).on("error", (error) => {
      console.log("connect", name, describe(error));
      done();
    });
  });

if (process.platform !== "win32") {
  console.log("Windows only");
} else {
  await listen("not-a-pipe");
  await listen("C:\\Windows\\not-a-pipe.sock");
  const name = "\\\\.\\pipe\\perry-pipe-name-errors";
  const owner = net.createServer().listen(name);
  await new Promise((ready) => owner.once("listening", ready));
  await listen(name);
  owner.close();
  await connect("\\\\.\\pipe\\perry-no-such-pipe");
  await connect("not-a-pipe");
  await connect("C:\\Windows\\win.ini");
}
