node:http: `res._implicitHeader()` called by a program runs `this.writeHead(this.statusCode)`, as Node does. The `compression` package sent an uncompressed body labelled gzip before.
