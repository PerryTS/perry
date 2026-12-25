The web and WASI runtimes build again. On WASI, `http.Agent` skips connections with unread data, a pending error or an end of stream when choosing a socket for the next request.
