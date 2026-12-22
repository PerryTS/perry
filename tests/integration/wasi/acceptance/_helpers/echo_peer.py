"""Host-side echo peer for the round-trip fixtures (dgram_rtt, tcp_rtt).

Echoes every UDP datagram and every SIZE bytes of TCP on loopback, each DELAY after it
arrives (so the guest has gone idle when the reply lands), prints
"<udp port> <tcp port>" once both are bound, and runs until it is killed.
A NATIVE request is answered instead with what ROUNDS round trips cost a native
client of this peer at that moment, in ms, padded to the size of a ping: the
time the peer and the loopback alone cost, which the guest's own time is judged
against. The guest asks between its own batches, so both sides are measured
under the same load. The WASI runner starts the peer for a fixture whose config
names it as "peer" and appends the printed words to the program arguments."""
import socket
import threading
import time

DELAY = 0.0002
ROUNDS = 200
SIZE = 16
NATIVE = b"native".ljust(SIZE)
PING = b"x" * SIZE
# A lost reply must end the measurement, not hang the guest until the runner's
# own timeout.
NATIVE_TIMEOUT = 10


def native_batch(round_trip) -> bytes:
    """The cost of one native batch, as the reply to a NATIVE request."""
    start = time.perf_counter()
    for _ in range(ROUNDS):
        round_trip()
    return f"{(time.perf_counter() - start) * 1000:.1f}".encode().ljust(SIZE)


def udp_native(sock: socket.socket, addr) -> None:
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
        client.settimeout(NATIVE_TIMEOUT)

        def round_trip() -> None:
            client.sendto(PING, sock.getsockname())
            client.recvfrom(64)

        sock.sendto(native_batch(round_trip), addr)


def udp(sock: socket.socket) -> None:
    while True:
        data, addr = sock.recvfrom(65536)
        if data == NATIVE:
            # This loop echoes the native client's pings too.
            threading.Thread(target=udp_native, args=(sock, addr), daemon=True).start()
            continue
        time.sleep(DELAY)
        sock.sendto(data, addr)


def tcp_native(address) -> bytes:
    with socket.create_connection(address, timeout=NATIVE_TIMEOUT) as client:
        client.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

        def round_trip() -> None:
            client.sendall(PING)
            client.recv(64)

        return native_batch(round_trip)


def tcp_conn(conn: socket.socket) -> None:
    conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    with conn:
        received = b""
        while data := conn.recv(65536):
            received += data
            while len(received) >= SIZE:
                message, received = received[:SIZE], received[SIZE:]
                if message == NATIVE:
                    conn.sendall(tcp_native(conn.getsockname()))
                    continue
                time.sleep(DELAY)
                conn.sendall(message)


def tcp(listener: socket.socket) -> None:
    while True:
        conn, _ = listener.accept()
        threading.Thread(target=tcp_conn, args=(conn,), daemon=True).start()


def main() -> None:
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.bind(("127.0.0.1", 0))
    t = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    t.bind(("127.0.0.1", 0))
    t.listen(8)
    threading.Thread(target=udp, args=(u,), daemon=True).start()
    threading.Thread(target=tcp, args=(t,), daemon=True).start()
    print(u.getsockname()[1], t.getsockname()[1], flush=True)
    threading.Event().wait()


if __name__ == "__main__":
    main()
