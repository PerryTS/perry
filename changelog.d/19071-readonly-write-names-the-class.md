The `TypeError` of a write to a read-only property names the object by its class
or constructor (`'#<Account>'`), as Node does, wherever the write is made.
Before, a direct write said `'#<Object>'`. Finding the name runs no getter and
no Proxy trap.
