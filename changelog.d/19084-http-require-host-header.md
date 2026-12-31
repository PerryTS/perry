`http.createServer({ requireHostHeader: false })` takes an HTTP/1.1 request
without a `Host`, and any server takes one whose `Host` is empty. Both got a
400. The 400 that a server still gives has Node's head.
