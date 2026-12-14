#!/usr/bin/env python3
"""Join one MCP client to one server. No daemon or Docker access here."""

import os
import selectors
import socket
import sys
from pathlib import Path

PATH = "/tmp/airc-workspace.sock" if "workspace" in sys.argv[1:] else "/tmp/airc-mcp.sock"


def relay(connection):
    with selectors.DefaultSelector() as poll:
        poll.register(0, selectors.EVENT_READ, connection.fileno())
        poll.register(connection, selectors.EVENT_READ, 1)
        while True:
            for key, _ in poll.select():
                data = memoryview(os.read(key.fd, 65536))
                if not data:
                    return
                while data:
                    data = data[os.write(key.data, data) :]


if __name__ == "__main__":
    with socket.socket(socket.AF_UNIX) as sock:
        if sys.argv[1:2] == ["listen"]:
            os.umask(0o077)
            Path(PATH).unlink(missing_ok=True)
            sock.bind(PATH)
            sock.listen(1)
            with sock.accept()[0] as client:
                relay(client)
        else:
            sock.connect(PATH)
            relay(sock)
