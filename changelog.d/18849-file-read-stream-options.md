`fs.createReadStream` does less work per stream: property names are interned, a property that already holds its value is not written again, and the stream's own options object is filled directly.
