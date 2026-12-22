#!/usr/bin/env python3
"""Measures the memory of 3lisx while many addresses attack it, see docs/PERFORMANCE.md.

Usage on Linux with cgroup v2, as root and from any directory:
    bench/attack.py <3lisx> <file for the results> [attack ...]

All limits keep their defaults. The attackers use addresses of 127.0.0.0/8, each as many
connections as one client gets. The memory is what `MemoryMax` of systemd counts, without
files that Linux can drop: the process, its sockets and the kernel.
"""

import asyncio
import base64
import http.client
import os
import signal
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

PORT = 8443
BACKEND = 9000
CLIENTS = 100
PER_CLIENT = 100
STREAMS = 32
GROUP = Path("/sys/fs/cgroup/3lisx-attack")
# More than the service gets, but the machine survives it.
MOST = os.environ.get("MEMORY_MAX", "5G")

CONFIG = """
version = 1

[[listener]]
name = "https"
address = "0.0.0.0:{port}"
protocol = "https"

[[certificate]]
name = "localhost"
chain = "{directory}/cert.pem"
key = "{directory}/key.pem"

[[upstream]]
name = "backend"
servers = ["http://127.0.0.1:{backend}"]

[[site]]
hosts = ["localhost"]
listeners = ["https"]
certificate = "localhost"

[[site.route]]
path = "/"
root = "{directory}/www"

[[site.route]]
path = "/backend"
upstream = "backend"

[[site]]
hosts = ["cached.localhost"]
listeners = ["https"]
certificate = "localhost"
cache = true

[[site.route]]
path = "/"
upstream = "backend"
"""


# --- HTTP/2, only what an attacker needs -------------------------------------------------


def frame(kind, flags, stream, content=b""):
    return len(content).to_bytes(3) + bytes([kind, flags]) + stream.to_bytes(4) + content


def number(value, bits):
    most = (1 << bits) - 1
    if value < most:
        return bytes([value])
    rest, text = value - most, bytes([most])
    while rest >= 128:
        text += bytes([rest % 128 + 128])
        rest //= 128
    return text + bytes([rest])


def field(name, value):
    return b"\0" + number(len(name), 7) + name.encode() + number(len(value), 7) + value.encode()


def opening():
    """Allows the server to send as much as it wants, and accepts its settings."""
    settings = (4).to_bytes(2) + (2**31 - 1).to_bytes(4)
    window = (2**31 - 1 - 65535).to_bytes(4)
    frames = frame(4, 0, 0, settings) + frame(4, 1, 0) + frame(8, 0, 0, window)
    return b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n" + frames


def request(stream, path, method="GET", junk=0, ends=True):
    head = field(":method", method) + field(":scheme", "https")
    head += field(":authority", f"localhost:{PORT}") + field(":path", path)
    for index in range(junk // 15000):
        head += field(f"x-junk-{index}", "x" * 15000)
    parts = [head[at : at + 16384] for at in range(0, len(head), 16384)]
    text = b""
    for index, part in enumerate(parts):
        flags = (1 if ends and index == 0 else 0) | (4 if index == len(parts) - 1 else 0)
        text += frame(1 if index == 0 else 9, flags, stream, part)
    return text


def streams(count, **how):
    return opening() + b"".join(request(1 + 2 * index, **how) for index in range(count))


def upload():
    """As much as the server accepts before a backend takes it."""
    head = opening() + request(1, "/backend/silent", method="POST", ends=False)
    return head + frame(0, 0, 1, b"x" * 16384) * 63


# --- The attacks: protocol, connections of each client, and what every connection sends ---

HTTP1, HTTP2 = "http/1.1", "h2"
HEAD = f"Host: localhost:{PORT}\r\n"


def get(path):
    return f"GET {path} HTTP/1.1\r\n{HEAD}\r\n".encode()


ATTACKS = {
    "idle": (HTTP1, PER_CLIENT, get("/small")),
    "idle-http2": (HTTP2, PER_CLIENT, opening() + request(1, "/small")),
    "unfinished-heads": (
        HTTP1,
        PER_CLIENT,
        f"GET / HTTP/1.1\r\n{HEAD}".encode() + (b"X-Junk: " + b"x" * 15000 + b"\r\n") * 4,
    ),
    "large-heads-http2": (HTTP2, 3, streams(STREAMS, path="/backend/silent", junk=60000)),
    "unread-files": (HTTP1, PER_CLIENT, get("/large")),
    "unread-files-http2": (HTTP2, 3, streams(STREAMS, path="/large")),
    "unread-answers": (HTTP1, PER_CLIENT, get("/backend/endless")),
    "unread-answers-http2": (HTTP2, 3, streams(STREAMS, path="/backend/endless")),
    # Few connections, because the attacker has to keep 1 MiB for each.
    "uploads-http2": (HTTP2, 5, upload()),
}
# Files that nobody reads need requests, unfinished heads only connections.
MIXED = ["unread-files-http2", "unfinished-heads"]
# The same when the cache, the compressed files and the log need all the memory that they may have.
FULL = "mixed-full"
COMPRESSED = 14
KEPT = 80


def connections(name):
    """Address, protocol and text of each."""
    parts = MIXED if name in ("mixed", FULL) else [name]
    addresses = [f"127.1.{i // 250}.{i % 250 + 1}" for i in range(CLIENTS)]
    for protocol, per_client, text in map(ATTACKS.get, parts):
        if len(parts) > 1:
            per_client = min(per_client, PER_CLIENT - 3)
        for _ in range(per_client):
            for address in addresses:
                yield address, protocol, text


async def attacker(address, protocol, text, gate, results):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    context.set_alpn_protocols([protocol])
    async with gate:
        try:
            _, writer = await asyncio.open_connection(
                "127.0.0.1", PORT, ssl=context, server_hostname="localhost",
                local_addr=(address, 0), limit=1,
            )
            writer.transport.pause_reading()
            writer.write(text)
            results["connected"] += 1
            results["writers"].append(writer)
        except OSError:
            results["refused"] += 1


# --- The backend and the server ----------------------------------------------------------


async def backend(reader, writer):
    try:
        head = await reader.readuntil(b"\r\n\r\n")
        if b"/silent" in head.split(b"\r\n")[0]:
            await asyncio.sleep(3600)
        if b"/kept" in head.split(b"\r\n")[0]:
            writer.write(b"HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\n"
                         b"Content-Length: 1000000\r\nConnection: close\r\n\r\n" + b"x" * 1000000)
            return await writer.drain()
        writer.write(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000000\r\n\r\n")
        while True:
            writer.write(b"x" * 65536)
            await writer.drain()
    except (OSError, asyncio.IncompleteReadError):
        pass
    finally:
        writer.close()


def prepare(directory):
    (directory / "www").mkdir()
    (directory / "www/small").write_text("small")
    with open(directory / "www/large", "wb") as file:
        file.truncate(100 << 20)
    for index in range(COMPRESSED):
        text = base64.b64encode(os.urandom(3 << 20))
        (directory / f"www/{index}.txt").write_bytes(text)
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
         "-nodes", "-days", "7", "-subj", "/CN=localhost", "-addext",
         "subjectAltName=DNS:localhost,DNS:cached.localhost", "-keyout", directory / "key.pem",
         "-out", directory / "cert.pem"],
        check=True, stderr=subprocess.DEVNULL,
    )
    config = CONFIG.format(port=PORT, backend=BACKEND, directory=directory)
    (directory / "config.toml").write_text(config)


def start(program, directory, reads_log):
    # systemd has done this already, if it runs.
    (GROUP.parent / "cgroup.subtree_control").write_text("+memory")
    GROUP.mkdir(exist_ok=True)
    # What an interrupted run has left would answer instead of the new server.
    (GROUP / "cgroup.kill").write_text("1")
    while (GROUP / "cgroup.procs").read_text():
        time.sleep(0.1)
    (GROUP / "memory.max").write_text(MOST)
    return subprocess.Popen(
        [program, "run", directory / "config.toml"],
        # Nobody reads from the pipe.
        stdout=subprocess.DEVNULL if reads_log else subprocess.PIPE,
        stderr=open(directory / "errors.log", "wb"),
        env={**os.environ, "STATE_DIRECTORY": str(directory), "RUNTIME_DIRECTORY": str(directory)},
        preexec_fn=lambda: (GROUP / "cgroup.procs").write_text(str(os.getpid())),
    )


def memory():
    """Process, sockets and the rest of the kernel, in MiB."""
    lines = (GROUP / "memory.stat").read_text().splitlines()
    stat = {name: int(value) for name, value in (line.split() for line in lines)}
    return [stat["anon"] >> 20, stat["sock"] >> 20, stat["kernel"] >> 20]


def ask(seconds):
    """How an innocent visitor sees the site, from an address of its own."""
    command = ["curl", "-sk", "-o", "/dev/null", "--max-time", str(seconds), "--interface",
               "127.9.9.9", "-w", "%{http_code} after %{time_total} s",
               f"https://localhost:{PORT}/small"]
    return subprocess.run(command, capture_output=True, text=True).stdout


class Connection(http.client.HTTPSConnection):
    """Names the host in TLS, without looking it up."""

    def connect(self):
        raw = socket.create_connection(("127.0.0.1", self.port), source_address=self.source_address)
        self.sock = self._context.wrap_socket(raw, server_hostname=self.host)


def fill_up():
    """Cache, compressed files and the lines that wait for a log that nobody reads."""
    def send(address, host, paths):
        connection = Connection(host, PORT, source_address=(address, 0),
                                context=ssl._create_unverified_context())
        for path in paths:
            headers = {"Accept-Encoding": "gzip", "User-Agent": "x" * 4000}
            connection.request("GET", path, headers=headers)
            answer = connection.getresponse()
            answer.read()
            assert answer.status == 200, (host, path, answer.status)

    send("127.9.9.8", "cached.localhost", [f"/kept/{index}" for index in range(KEPT)])
    send("127.9.9.8", "localhost", [f"/{index}.txt" for index in range(COMPRESSED)])
    lines = ["/small?" + "x" * 4000] * 2500
    threads = [threading.Thread(target=send, args=(f"127.9.8.{i + 1}", "localhost", lines))
               for i in range(8)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


async def watch(highest):
    while True:
        now = memory()
        if sum(now) > sum(highest):
            highest[:] = now
        await asyncio.sleep(0.1)


async def measure(program, name):
    with tempfile.TemporaryDirectory() as place:
        directory = Path(place)
        prepare(directory)
        server = start(program, directory, name != FULL)
        while not (await asyncio.to_thread(ask, 1)).startswith("200"):
            if server.poll() is not None:
                sys.exit((directory / "errors.log").read_text())
            await asyncio.sleep(0.1)
        if name == FULL:
            try:
                await asyncio.to_thread(fill_up)
            except Exception:
                server.kill()
                raise
        before, highest = memory(), [0, 0, 0]
        watcher = asyncio.create_task(watch(highest))
        gate = asyncio.Semaphore(200)
        results = {"connected": 0, "refused": 0, "writers": []}
        began = time.monotonic()
        await asyncio.gather(*(attacker(*each, gate, results) for each in connections(name)))
        seconds = time.monotonic() - began
        await asyncio.sleep(5)
        visitor = await asyncio.to_thread(ask, 20)
        watcher.cancel()
        state = "running" if server.poll() is None else f"ended with {server.returncode}"
        for writer in results["writers"]:
            writer.transport.abort()
        await asyncio.sleep(10)
        after = memory() if server.poll() is None else [0, 0, 0]
        if server.poll() is None:
            server.send_signal(signal.SIGKILL)
        server.wait()
    return [
        name, results["connected"], results["refused"], f"{seconds:.0f}", sum(before),
        sum(highest), *highest, sum(after), visitor, state,
    ]


async def main(program, output, names):
    await asyncio.start_server(backend, "127.0.0.1", BACKEND, backlog=4096)
    columns = "attack,connections,refused,seconds,before_mib,highest_mib,process_mib," \
        "sockets_mib,kernel_mib,after_mib,visitor,server"
    with open(output, "w") as file:
        print(columns, file=file)
        for name in names:
            row = ",".join(map(str, await measure(program, name)))
            print(row, flush=True)
            print(row, file=file, flush=True)


if __name__ == "__main__":
    program, output, *names = sys.argv[1:]
    asyncio.run(main(program, output, names or [*ATTACKS, "mixed", FULL]))
