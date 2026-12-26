`fs.createWriteStream` takes its pending writes from a queue that does not move the rest. 100,000 writes without waiting for `drain` take 3.7 times fewer instructions and 0.5 s instead of 3.2.
