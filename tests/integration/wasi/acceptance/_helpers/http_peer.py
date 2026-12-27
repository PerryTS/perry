"""An HTTP/1.1 server beside the guest: every body names the connection and its request count.

`/end` ends the connection right behind its response, without announcing it.
"""
import itertools
import socketserver

numbers = itertools.count(1)


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        connection = next(numbers)
        for request in itertools.count(1):
            line = self.rfile.readline()
            if not line:
                return
            while self.rfile.readline().strip():
                pass
            body = f"connection {connection} request {request}".encode()
            self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n%s" % (len(body), body))
            if line.split()[1] == b"/end":
                return


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True


with Server(("127.0.0.1", 0), Handler) as server:
    print(server.server_address[1], flush=True)
    server.serve_forever()
