"""Local integration test for Pumpkin 0.3.0, Java protocol 778. Python 3.11+, stdlib only.

Creates a temporary offline world listening only on loopback, starts the supplied
Pumpkin binary and drives test players. Never points at an existing server.
"""

import argparse
import contextlib
import io
import os
import queue
import re
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time
import uuid
from pathlib import Path

HOST = "127.0.0.1"
PROTOCOL = 778
CONFIG = """
allow_nether = false
allow_end = false
allow_chat_reports = false
use_favicon = false
[telemetry]
enabled = false
[networking.java]
address = "127.0.0.1:{port}"
online_mode = false
encryption = false
view_distance = 3
simulation_distance = 3
keep_alive_time = 5
[networking.java.compression]
enabled = false
[networking.bedrock]
enabled = false
online_mode = false
[networking.bedrock.authentication]
enabled = false
[networking.bedrock.nethernet]
enabled = false
[networking.lan_broadcast]
enabled = false
[networking.query]
enabled = false
[networking.management]
enabled = false
[plugins.overrides.tabtps]
enabled = true
allowed_permissions = ["fs.read.data", "fs.write.data", "sys.info.cpu", "sys.info.ram"]
loopback_only = true
"""


def var(n):
    out = bytearray()
    while n >= 128:
        out.append(128 | n & 127)
        n >>= 7
    out.append(n)
    return bytes(out)


def string(s):
    b = s.encode()
    return var(len(b)) + b


def number(stream):
    n = 0
    for i in range(5):
        value = stream.read(1)
        if not value:
            raise EOFError("server closed connection")
        n |= (value[0] & 127) << (7 * i)
        if value[0] < 128:
            return n
    raise ValueError("oversized VarInt")


def unpack(stream, fmt):
    return struct.unpack(">" + fmt, stream.read(struct.calcsize(">" + fmt)))[0]


def nbt_string(stream):
    return stream.read(unpack(stream, "H")).decode("utf-8", "replace")


def nbt(stream, kind=None):
    if kind is None:
        kind = unpack(stream, "B")
    if kind in range(1, 7):
        return unpack(stream, "bhiqfd"[kind - 1])
    if kind == 8:
        return nbt_string(stream)
    if kind == 9:
        entry = unpack(stream, "B")
        return [nbt(stream, entry) for _ in range(unpack(stream, "i"))]
    if kind == 10:
        obj = {}
        while child := unpack(stream, "B"):
            key = nbt_string(stream)
            obj[key] = nbt(stream, child)
        return obj
    if kind in (7, 11, 12):
        return stream.read(unpack(stream, "i") * {7: 1, 11: 4, 12: 8}[kind])
    raise ValueError(f"unsupported NBT tag {kind}")


def plain(component):
    if isinstance(component, str):
        return component
    if isinstance(component, list):
        return "".join(plain(v) for v in component)
    return (
        component.get("text", component.get("translate", ""))
        + plain(component.get("with", []))
        + plain(component.get("extra", []))
    )


class Client:
    def __init__(self, port, name):
        self.name = name
        self.sock = socket.create_connection((HOST, port), 12)
        self.stream = self.sock.makefile("rb")
        self.events = queue.Queue()
        self.write_lock = threading.Lock()
        self.log = []
        self.next_command = 0.0
        self.closed = False
        try:
            self.handshake(port)
        except Exception:
            self.close()
            raise
        threading.Thread(target=self.listen, daemon=True).start()

    def close(self):
        self.closed = True
        with contextlib.suppress(OSError):
            self.sock.shutdown(socket.SHUT_RDWR)
        self.stream.close()
        self.sock.close()

    def send(self, packet, data=b""):
        msg = var(packet) + data
        with self.write_lock:
            self.sock.sendall(var(len(msg)) + msg)

    def recv(self):
        size = number(self.stream)
        if not 1 <= size <= 16_777_216:
            raise ValueError(f"packet size {size}")
        data = io.BytesIO(self.stream.read(size))
        return number(data), data

    def handshake(self, port):
        self.send(0, var(PROTOCOL) + string(HOST) + struct.pack(">H", port) + var(2))
        self.send(
            0, string(self.name) + uuid.uuid5(uuid.NAMESPACE_DNS, self.name).bytes
        )
        while True:
            packet, body = self.recv()
            if packet == 2:
                self.send(3)
                break
            if packet == 6:
                self.send(5)
            else:
                raise ValueError(f"login {packet}: {body.read(300)}")
        self.send(0, string("en_us") + bytes([3, 0, 1, 127, 1, 0, 1, 0]))
        while True:
            packet, body = self.recv()
            if packet == 15:
                self.send(7, b"\0")  # no cached packs
            elif packet == 4:
                self.send(4, body.read())
            elif packet == 3:
                self.send(3)
                return
            elif packet == 2:
                raise ValueError(f"configuration: {body.read(300)}")

    def listen(self):
        try:
            self.sock.settimeout(30)
            while not self.closed:
                packet, data = self.recv()
                if packet == 74:
                    teleport = number(data)
                    pos = data.read(24)
                    data.read(24)  # velocity
                    self.send(0, var(teleport) + pos + data.read(8))
                    self.send(44)
                    self.events.put(("ready", self.name))
                elif packet == 46:
                    self.send(28, data.read())
                elif packet == 12:
                    self.send(11, struct.pack(">f", 8.0))
                elif packet == 33:
                    raise ValueError(f"disconnected: {plain(nbt(data))}")
                elif packet == 125:
                    msg = plain(nbt(data))
                    self.events.put(("action" if unpack(data, "B") else "chat", msg))
                elif packet == 126:
                    self.events.put(("tab", plain(nbt(data)) + "|" + plain(nbt(data))))
                elif packet == 90:
                    self.events.put(("action", plain(nbt(data))))
                elif packet == 10:
                    key = data.read(16)
                    action = number(data)
                    if action in (0, 3):
                        title = plain(nbt(data))
                        if action == 0:
                            self.events.put(
                                (
                                    "boss-add",
                                    (
                                        key,
                                        title,
                                        unpack(data, "f"),
                                        number(data),
                                        number(data),
                                    ),
                                )
                            )
                        self.events.put(("boss", title))
                    elif action == 1:
                        self.events.put(("boss-remove", key))
                    elif action == 2:
                        self.events.put(("boss-health", unpack(data, "f")))
        except Exception as e:  # noqa: BLE001 - propagate worker failures to the test thread.
            if not self.closed:
                self.events.put(("failure", e))

    def command(self, text):
        # Respect the server's default command pacing in non-OP sessions.
        until = self.next_command - time.monotonic()
        if until > 0:
            time.sleep(until)
        self.send(7, string(text))
        self.next_command = time.monotonic() + 0.70

    def wait(self, kind, check=lambda _: True, timeout=6):
        deadline = time.monotonic() + timeout
        seen = []
        while (left := deadline - time.monotonic()) > 0:
            try:
                k, v = self.events.get(timeout=left)
            except queue.Empty:
                break
            if k == "failure":
                raise v
            self.log.append((k, v))
            if k == kind and check(v):
                return v
            seen.append((k, v))
        raise AssertionError(f"{self.name}: missing {kind}, observed {seen[-8:]}")

    def collect(self, seconds):
        end = time.monotonic() + seconds
        out = []
        while (left := end - time.monotonic()) > 0:
            try:
                k, v = self.events.get(timeout=left)
            except queue.Empty:
                break
            if k == "failure":
                raise v
            out.append((k, v))
            self.log.append((k, v))
        return out


class Server:
    def __init__(self, path, binary):
        self.config = path / "plugins/data/tabtps/tabtps.toml"
        with socket.socket() as probe:
            probe.bind((HOST, 0))
            self.port = probe.getsockname()[1]
        (path / "pumpkin.toml").write_text(CONFIG.format(port=self.port))
        env = dict(
            os.environ,
            HTTP_PROXY="http://127.0.0.1:9",
            HTTPS_PROXY="http://127.0.0.1:9",
        )
        self.proc = subprocess.Popen(
            [str(binary)],
            cwd=path,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=env,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        self.lines = []
        self.q = queue.Queue()
        self.clients = []
        threading.Thread(target=self.read_output, daemon=True).start()

    def read_output(self):
        for line in self.proc.stdout:
            line = re.sub(r"\033\[[0-9;]*[mK]", "", line.rstrip())
            self.lines.append(line)
            self.q.put(line)

    def wait(self, text, timeout=8):
        deadline = time.monotonic() + timeout
        while (left := deadline - time.monotonic()) > 0:
            try:
                line = self.q.get(timeout=left)
            except queue.Empty:
                break
            if text in line:
                return line
        raise AssertionError(f"missing console output: {text}")

    def player(self, name):
        client = Client(self.port, name)
        self.clients.append(client)
        client.wait("ready", timeout=15)
        return client

    def send(self, command):
        self.proc.stdin.write(command + "\n")
        self.proc.stdin.flush()

    def run(self, command, expected):
        self.send(command)
        return self.wait(expected)

    def stop(self):
        for client in self.clients:
            if not client.closed:
                client.close()
        if self.proc.poll() is None:
            self.proc.stdin.write("stop\n")
            self.proc.stdin.flush()
            try:
                self.proc.wait(18)
            except subprocess.TimeoutExpired:
                self.proc.terminate()
                self.proc.wait(8)
                raise
        assert self.proc.returncode == 0, self.proc.returncode


def ready(server):
    server.wait("Loaded tabtps (", 30)
    server.wait(f"127.0.0.1:{server.port}")
    assert server.config.is_file(), "missing initial configuration"


def values(events, kind):
    return [v for k, v in events if k == kind]


def silent(events):
    assert not any(
        k in {"action", "boss", "tab", "boss-add", "boss-health"} and v not in ("", "|")
        for k, v in events
    ), events[-10:]


def active(events, header="", tps=None):
    expected = r"\d+\.\d{2}" if tps is None else re.escape(tps)
    stats = rf"TPS: {expected} MSPT: \d+\.\d{{2}}"
    for key, rx in [
        ("tab", re.escape(header + "|") + stats),
        ("action", stats + r" Ping: \d+ms"),
        ("boss", stats + r" Ping: \d+ms"),
    ]:
        assert any(re.fullmatch(rx, x) for x in values(events, key)), (
            key,
            events[-10:],
        )


def ask(player, command, phrase):
    player.command(command)
    return player.wait("chat", lambda x: phrase in x)


def toggle(player, channel, status):
    ask(player, "tabtps toggle " + channel, f"{channel}: {status}")


def exercise(s):
    ready(s)
    default = s.config.read_text()
    print("PASS: loaded component and created config on loopback")
    a = s.player("TabTestA")
    b = s.player("TabTestB")
    silent(a.collect(0.5))
    silent(b.collect(0.2))
    assert re.fullmatch(r"\[TabTPS\] TabTestA: \d+ms", ask(a, "ping", "TabTestA:"))
    ask(a, "tabtps", "/tabtps toggle")
    assert "/tabtps reload" not in ask(a, "tabtps help", "/tabtps toggle")
    query = ask(a, "tabtps help toggle", "/tabtps toggle")
    assert "/ping" not in query
    ask(a, "tabtps help reload", "No matching commands")
    ask(a, "tabtps about", "TabTPS for Pumpkin")
    for text in ("ping TabTestB", "tabtps reload", "tabtps tps"):
        a.command(text)
        v = a.wait("chat")
        print("permission:", text, v)
        assert "Permission denied" in v, v
    print("PASS: non-OP command permissions and self ping")
    for channel in ("tab", "bossbar", "actionbar"):
        toggle(a, channel, "on")
    active(a.collect(1.1))
    bars = values(a.log, "boss-add")
    assert len(bars) == 1, bars
    key, title, health, color, division = bars[0]
    assert (
        "TPS:" in title
        and "MSPT:" in title
        and 0 <= health <= 1
        and color in (2, 3, 4)
        and division == 4
    ), bars
    silent(b.collect(0.3))
    print("PASS: concurrent TAB, scoped boss bar and action bar + viewer isolation")
    for channel in ("bossbar", "tab", "actionbar"):
        toggle(a, channel, "off")
    a.collect(0.7)
    assert values(a.log, "boss-remove") == [key], a.log[-10:]
    assert "|" in values(a.log, "tab") and "" in values(a.log, "action"), a.log[-10:]
    silent(a.collect(0.6))
    print("PASS: disabled all channels, removed the same boss and cleared overlays")
    for channel in ("tab", "bossbar", "actionbar"):
        toggle(a, channel, "on")
    active(a.collect(0.8))
    prefs = list((s.config.parent / "players").glob("*.txt"))
    assert len(prefs) == 1 and prefs[0].read_bytes() == b"111", prefs
    print("PASS: repeated toggles, persisted single player preferences")
    s.run("ping TabTestB", "[TabTPS] TabTestB:")
    for cmd in ("pingall", "pingall 1"):
        s.run(cmd, "Ping 1/1 | 2 online")
        rows = [s.wait("  TabTest") for _ in range(2)]
        samples = [
            (int(ms), name)
            for row in rows
            for name, ms in re.findall(r"  (TabTest[AB]): (\d+)ms", row)
        ]
        assert {n for _, n in samples} == {
            "TabTestA",
            "TabTestB",
        } and samples == sorted(samples), rows
    for cmd in ("memory", "mem", "ram"):
        msg = s.run(cmd, "[TabTPS] Host RAM:")
        assert "MiB" in msg, msg
    for cmd in ("tickinfo", "mspt", "tabtps tps"):
        msg = s.run(cmd, "[TabTPS] TPS:")
        assert "MSPT:" in msg and "Players: 2/" in msg, msg
        s.wait("[TabTPS] Measured TPS |")
        s.wait("MSPT avg/min/max (")
        s.wait("Logical CPUs:")
    native = s.run("tps", "TPS: ")
    assert "[TabTPS]" not in native and "MSPT: " in native, native
    print(
        "PASS: native /tps unaffected, console stats, tick timings, memory, aliases, ping target and paginated summary"
    )
    s.run("op TabTestB", "TabTestB")
    ask(b, "ping TabTestA", "[TabTPS] TabTestA:")
    ask(b, "tabtps reload", "Configuration reloaded")
    ask(b, "tickinfo", "Measured TPS |")
    s.run("deop TabTestB", "TabTestB")
    b.collect(0.5)
    ask(b, "tabtps reload", "Permission denied")
    print("PASS: OP permissions granted and revoked live")
    s.config.write_text("invalid = \n")
    s.run("tabtps reload", "Reload rejected")
    active(a.collect(0.7))
    silent(b.collect(0.1))
    print("PASS: invalid config preserved running displays")
    s.config.write_text(
        default.replace("header = []", 'header = ["players"]').replace(
            'fill = "MSPT"', 'fill = "TPS"'
        )
    )
    pos = len(a.log)
    s.run("tabtps reload", "Configuration reloaded")
    a.collect(1.1)
    events = a.log[pos:]
    assert any(
        re.fullmatch(r"Players: 2/\d+\|TPS: .*", v) for v in values(events, "tab")
    ), events[-10:]
    bars = values(events, "boss-add")
    assert len(bars) == 1 and 0 <= bars[0][2] <= 1, bars
    print("PASS: reloaded TAB header and boss bar mode on live sessions")
    s.config.write_text(
        default.replace("enable_on_login = false", "enable_on_login = true")
    )
    prefs[0].write_bytes(b"10x")
    s.run("tabtps reload", "Configuration reloaded")
    a.collect(0.5)
    silent(a.collect(0.6))
    ask(a, "tabtps toggle tab", "Cannot read preferences")
    assert prefs[0].read_bytes() == b"10x"
    prefs[0].write_bytes(b"111")
    b.collect(0.1)
    print("PASS: damaged settings fail closed and are not overwritten")
    s.config.write_text(default.replace("allow = true", "allow = false"))
    s.run("tabtps reload", "Configuration reloaded")
    a.collect(0.6)
    silent(a.collect(0.7))
    a.command("tabtps toggle tab")
    denied = a.wait("chat")
    assert "Permission denied" in denied, denied
    assert prefs[0].read_bytes() == b"111"
    b.collect(0.2)
    print("PASS: display policy overrides saved choices and rejects disabled toggles")
    s.config.write_text(default.replace("tabtps:defaultdisplay", "tabtps:profile.vip"))
    s.run("tabtps reload", "Configuration reloaded")
    silent(a.collect(0.5))
    s.config.write_text(
        default.replace("enable_on_login = false", "enable_on_login = true")
    )
    s.run("tabtps reload", "Configuration reloaded")
    active(a.collect(0.8))
    active(b.collect(0.6))
    print("PASS: restricted profile and login defaults for a second player")
    s.config.write_text(default)
    s.run("tabtps reload", "Configuration reloaded")
    b.collect(0.4)
    silent(b.collect(0.5))
    active(a.collect(0.6))
    s.run("tick rate 10", "10.0")
    active(a.collect(1.0), tps="10.00")
    s.run("tick rate 20", "20.0")
    active(a.collect(1.0), tps="20.00")
    s.send("tick freeze")
    s.run("tickinfo", "[TabTPS] TPS: 0.00")
    s.wait("[TabTPS] Ticks frozen")
    # Pumpkin invokes the plugin scheduler only in tick_worlds(), not while
    # frozen. /tickinfo is live, but display packets must pause and resume.
    a.collect(0.25)
    silent(a.collect(0.8))
    s.send("tick unfreeze")
    active(a.collect(1.0), tps="20.00")
    print("PASS: dynamic 10/20 tick target, freeze and unfreeze")
    a.close()
    s.wait("TabTestA left")
    again = s.player("TabTestA")
    active(again.collect(1.0))
    silent(b.collect(0.2))
    print("PASS: disconnect, UUID-based reconnect and player isolation")


def restarted(s):
    ready(s)
    a = s.player("TabTestA")
    b = s.player("TabTestB")
    active(a.collect(1.0))
    assert len(values(a.log, "boss-add")) == 1
    silent(b.collect(0.6))
    print("PASS: preserved enabled and disabled states after full restart")


def soak(s, seconds):
    ready(s)
    s.config.write_text(
        s.config.read_text().replace(
            "enable_on_login = false", "enable_on_login = true"
        )
    )
    s.run("tabtps reload", "Configuration reloaded")
    clients = [s.player(f"TabSoak{i:02}") for i in range(12)]
    for page, count in [(1, 10), (2, 2)]:
        s.run(f"pingall {page}", f"Ping {page}/2 | 12 online")
        names = [s.wait("  TabSoak").split(":", 1)[0].strip() for _ in range(count)]
        assert len(set(names)) == count and set(names) <= {c.name for c in clients}, (
            names
        )
    s.run("pingall 3", "Page out of range")
    print("PASS: real /pingall pages (10+2 players) and rejected page 3")
    start = time.monotonic()
    while time.monotonic() - start < seconds:
        for c in clients:
            c.collect(0.125)
    duration = time.monotonic() - start
    for c in clients:
        active(c.log)
        assert len(values(c.log, "boss-add")) == 1
        assert not values(c.log, "boss-remove")
        for key in ("tab", "action", "boss"):
            assert len(values(c.log, key)) >= duration * 2, (
                key,
                len(values(c.log, key)),
            )
    assert len({values(c.log, "boss-add")[0][0] for c in clients}) == len(clients)
    msg = s.run("tickinfo", "[TabTPS] Measured TPS |")
    total = sum(
        len(values(c.log, k)) for c in clients for k in ("tab", "action", "boss")
    )
    if seconds >= 60:
        assert "1m: warming" not in msg, msg
    print(
        f"PASS: {duration:.1f}s / {len(clients)} concurrent players, {total} updates, unique boss bars, {msg}"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pumpkin", type=Path)
    parser.add_argument("wasm", type=Path)
    parser.add_argument(
        "--soak",
        type=int,
        default=0,
        help="optional wall-clock seconds with 12 local clients (60+ tests 1m TPS)",
    )
    args = parser.parse_args()
    if not __debug__:
        parser.error("assertions must be enabled; do not run with -O")
    if not 0 <= args.soak <= 3600:
        parser.error("--soak must be in [0, 3600]")
    with tempfile.TemporaryDirectory(prefix="tabtps-smoke-") as tmp:
        path = Path(tmp)
        (path / "plugins").mkdir()
        shutil.copyfile(args.wasm, path / "plugins/tabtps.wasm")
        runs = [exercise, restarted]
        if args.soak:
            runs.append(lambda server: soak(server, args.soak))
        for run in runs:
            s = Server(path, args.pumpkin.resolve())
            try:
                run(s)
            except Exception:
                print(*s.lines[-25:], sep="\n")
                raise
            finally:
                s.stop()
            errors = [
                line for line in s.lines if " ERROR " in line or "panicked at" in line
            ]
            assert not errors, errors
    print("PASS: clean shutdown; removed disposable server and world")


if __name__ == "__main__":
    main()
