// The UTF-8 bytes of a lone surrogate are those of U+FFFD.
process.stdout.write("a\ud800b\n");
process.stdout.write("\udc00\ud83d\ude00\ud83d\n");
process.stdout.write("x".repeat(50) + "\ud800y\n");
process.stdout.write("é\ud800é\n", "utf8");
process.stdout.write("\ud800");
process.stdout.write("\udc00\n");
process.stderr.write("e\ud800\n");
