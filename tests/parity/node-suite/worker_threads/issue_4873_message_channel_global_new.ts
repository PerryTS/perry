// Regression test for #4873: bare `new MessageChannel()` as a *global* constructor must (a) link
// standalone — previously it emitted a call to the stdlib-only
// `js_worker_threads_message_channel_new`, leaving an undefined symbol unless something else in the ...
// Graph that *does* import `node:worker_threads`: the global constructor must delegate to the
// registered worker_threads factory, so paired-port message delivery (`receiveMessageOnPort`) works
// on a channel created via the bare global form.
import { receiveMessageOnPort } from "node:worker_threads";
const c = new MessageChannel();
c.port1.postMessage({ n: 7 });
const received = receiveMessageOnPort(c.port2);
console.log(JSON.stringify(received));
c.port1.close();
c.port2.close();
