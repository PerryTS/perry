import dgram from "node:dgram";

/** An answering socket and an asking one; every question waits for its answer. */
export async function ask(rounds: number, name: string) {
  const server = dgram.createSocket("udp4");
  server.on("message", (message, peer) => {
    server.send(`re ${message}`, peer.port, peer.address);
  });
  await new Promise<void>((resolve) => server.bind(0, "127.0.0.1", () => resolve()));
  const { port } = server.address();

  const client = dgram.createSocket("udp4");
  let answered = (_text: string) => {};
  client.on("message", (message) => answered(message.toString()));
  await new Promise<void>((resolve) => client.bind(0, "127.0.0.1", () => resolve()));

  let right = 0;
  let sent = 0;
  for (let i = 0; i < rounds; i++) {
    const text = `${name} ${i}`;
    const answer = new Promise<string>((resolve) => (answered = resolve));
    client.send(text, port, "127.0.0.1", (error) => {
      if (error === null) sent++;
    });
    if ((await answer) === `re ${text}`) right++;
  }
  await new Promise<void>((resolve) => client.close(() => resolve()));
  return { server, result: `${right} answers, ${sent} sent` };
}
