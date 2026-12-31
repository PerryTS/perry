`res.shouldKeepAlive` of a `node:http` response starts as the request asks and
decides whether the connection is kept; setting it had no effect. An HTTP/1.0
answer without a length ends its connection also when the handler sets
`Connection: keep-alive`: the client saw no end of the body, or a header the
handler did not write.
