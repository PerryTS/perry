`fs.watchFile` on a file that does not exist calls its listener once, with two empty `Stats`, as Node does. It stayed silent until the file appeared.
