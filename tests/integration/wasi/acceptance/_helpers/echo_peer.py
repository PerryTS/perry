"""Host-side echo peer for the round-trip fixtures (dgram_rtt, tcp_rtt).

Echoes every UDP datagram and every TCP read on loopback, each DELAY after it
arrives (so the guest has gone idle when the reply lands), prints
"<udp port> <tcp port> <udp floor ms> <tcp floor ms>" once both are bound, and
runs until it is killed. The floors are what a native client measures for ROUNDS
round trips against this peer on this machine, the best of BATCHES: the time
the peer and the loopback alone cost, which the guest's own time is judged
against. The WASI runner starts it for a fixture whose config names it as
"peer" and appends the printed words to the program arguments."""
import socket
import sys
import threading
import time

DELAY = 0.0002
ROUNDS = 200
# The runner reads the ports line before its own timeout starts, so a lost
# reply during calibration must end the peer, not wait for it.
CALIBRATION_TIMEOUT = 10
BATCHES = 5


def udp(sock: socket.socket) -> None:
    while True:
        data, addr = sock.recvfrom(65536)
        time.sleep(DELAY)
        sock.sendto(data, addr)


def tcp_conn(conn: socket.socket) -> None:
    conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    with conn:
        while data := conn.recv(65536):
            time.sleep(DELAY)
            conn.sendall(data)


def tcp(listener: socket.socket) -> None:
    while True:
        conn, _ = listener.accept()
        threading.Thread(target=tcp_conn, args=(conn,), daemon=True).start()


def floor_ms(round_trip) -> int:
    """The best of BATCHES native batches of ROUNDS round trips, in whole ms."""
    best = float("inf")
    for batch in range(BATCHES + 1):
        start = time.perf_counter()
        for _ in range(ROUNDS):
            round_trip()
        if batch:  # the first batch warms the sockets and the threads up
            best = min(best, (time.perf_counter() - start) * 1000)
    return int(best) + 1


def main() -> None:
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.bind(("127.0.0.1", 0))
    t = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    t.bind(("127.0.0.1", 0))
    t.listen(8)
    threading.Thread(target=udp, args=(u,), daemon=True).start()
    threading.Thread(target=tcp, args=(t,), daemon=True).start()
    udp_client = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp_client.bind(("127.0.0.1", 0))
    udp_client.settimeout(CALIBRATION_TIMEOUT)
    udp_target = u.getsockname()

    def udp_round_trip() -> None:
        udp_client.sendto(b"x" * 16, udp_target)
        udp_client.recvfrom(64)

    tcp_client = socket.create_connection(t.getsockname(), timeout=CALIBRATION_TIMEOUT)
    tcp_client.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    def tcp_round_trip() -> None:
        tcp_client.sendall(b"x" * 16)
        tcp_client.recv(64)

    floors = floor_ms(udp_round_trip), floor_ms(tcp_round_trip)
    udp_client.close()
    tcp_client.close()
    print(u.getsockname()[1], t.getsockname()[1], *floors, flush=True)
    threading.Event().wait()


if __name__ == "__main__":
    main()
