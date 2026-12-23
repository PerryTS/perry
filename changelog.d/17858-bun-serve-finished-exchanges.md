- **`Bun.serve` lets go of an exchange when its response is sent.** It kept the
  request and the response until the connection closed, about 6 KB per request
  on a keep-alive connection. A handler that returns something other than a
  `Response` also no longer risks writing the error response to an object the
  collector has moved.
