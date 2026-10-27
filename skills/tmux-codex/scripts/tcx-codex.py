#!/usr/bin/env python3
"""Talk to the shared Codex server of one Codex home (its control socket).

Usage: tcx-codex.py <codex_home> loaded            loaded thread ids, one per line
       tcx-codex.py <codex_home> info <thread>     "<cwd> <parent|-> <last-turn-status> <queued>"
       tcx-codex.py <codex_home> stop <thread>     clear its queue, interrupt a running
                                                   turn, archive it; prints what it did
       tcx-codex.py <codex_home> others <cwd> <thread|->
                                                   other loaded top-level threads in cwd:
                                                   "<id> <last-turn-status> <queued>"
Exit 0 ok, 1 RPC error, 4 no server for that home (nothing to act on).

The server keeps a thread loaded after its TUI is gone and runs queued input
on it, so a lane's old thread can keep working with no pane. Callers pass the
lane's recorded codex_home and thread; this never picks threads by itself.
"""
import json, os, socket, struct, sys


class Server:
    def __init__(self, home):
        path = os.path.join(home, "app-server-control", "app-server-control.sock")
        self.s = socket.socket(socket.AF_UNIX)
        try:
            self.s.connect(path)
        except OSError:
            sys.exit(4)
        self.s.settimeout(20)
        self.s.sendall(b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n"
                       b"Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
                       b"Sec-WebSocket-Version: 13\r\n\r\n")
        self.buf = b""
        while b"\r\n\r\n" not in self.buf:
            self.buf += self.s.recv(4096)
        self.buf = self.buf.split(b"\r\n\r\n", 1)[1]
        self.n = 0
        self.call("initialize", {"clientInfo": {"name": "tcx", "version": "3"},
                                 "capabilities": {"experimentalApi": True}})
        self.send({"method": "initialized"})

    def recvn(self, n):
        while len(self.buf) < n:
            d = self.s.recv(65536)
            if not d:
                raise EOFError
            self.buf += d
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def frame(self):
        msg = b""
        while True:
            b0, b1 = self.recvn(2)
            n = b1 & 0x7f
            if n == 126:
                n = struct.unpack(">H", self.recvn(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self.recvn(8))[0]
            msg += self.recvn(n)
            if b0 & 0x80:
                if b0 & 0x0f == 1:
                    return json.loads(msg)
                msg = b""

    def send(self, obj):
        data = json.dumps(obj).encode()
        mask, n = os.urandom(4), len(data)
        if n < 126:
            hdr = bytes([0x81, 0x80 | n])
        elif n < 65536:
            hdr = bytes([0x81, 0x80 | 126]) + struct.pack(">H", n)
        else:
            hdr = bytes([0x81, 0x80 | 127]) + struct.pack(">Q", n)
        self.s.sendall(hdr + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def call(self, method, params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": params})
        while True:
            j = self.frame()
            if j.get("id") == self.n:
                if "error" in j:
                    raise RuntimeError(j["error"].get("message", "rpc error"))
                return j["result"]


def thread_info(srv, tid):
    try:
        t = srv.call("thread/read", {"threadId": tid, "includeTurns": True})["thread"]
        turns = t.get("turns") or [{}]
    except RuntimeError:
        # Ephemeral threads and some kinds refuse includeTurns.
        t, turns = srv.call("thread/read", {"threadId": tid})["thread"], [{}]
    queued = srv.call("thread/queue/list", {"threadId": tid}).get("data", [])
    return t, turns[-1], queued


def main(argv):
    arity = {"loaded": 3, "info": 4, "stop": 4, "others": 5}
    if len(argv) < 3 or arity.get(argv[2]) != len(argv):
        sys.stderr.write(__doc__ or "")
        return 2
    srv = Server(argv[1])
    try:
        if argv[2] == "loaded":
            print("\n".join(srv.call("thread/loaded/list", {})["data"]))
            return 0
        if argv[2] == "others":
            cwd, keep = os.path.realpath(argv[3]), argv[4]
            for tid in srv.call("thread/loaded/list", {})["data"]:
                if tid == keep:
                    continue
                try:
                    t, last, queued = thread_info(srv, tid)
                except RuntimeError:
                    continue
                # Subagents belong to their parent thread, never a second worker.
                if t.get("parentThreadId") or os.path.realpath(t.get("cwd", "")) != cwd:
                    continue
                print(tid, last.get("status", "-"), len(queued))
            return 0
        tid = argv[3]
        t, last, queued = thread_info(srv, tid)
        if argv[2] == "info":
            print(t["cwd"], t.get("parentThreadId") or "-", last.get("status", "-"), len(queued))
            return 0
        for q in queued:
            srv.call("thread/queue/delete", {"threadId": tid, "queuedSubmissionId": q["id"]})
            print("deleted queued", q["id"])
        if last.get("status") == "inProgress":
            srv.call("turn/interrupt", {"threadId": tid, "turnId": last["id"]})
            print("interrupted", last["id"])
        srv.call("thread/archive", {"threadId": tid})
        print("archived", tid)
        return 0
    except (RuntimeError, OSError, EOFError) as e:
        sys.stderr.write(f"tcx-codex: {e}\n")
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
