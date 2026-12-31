A `node:http` server answers 1 to 2 % more small requests per second: the event
loop (turnloop 0.1.0-beta.3) asks the kernel for fewer socket events.
