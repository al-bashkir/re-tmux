#!/bin/sh
# Fails on tmux 3.8 on purpose: c/f and c/b give a colour of a terminal with few colours.

# The c/f and c/b formats of a client give the nearest colour that its terminal
# has: with 8 colours, not a bright one. The terminal here answers no query, so
# it has only what its terminfo entry says.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
command -v python3 >/dev/null || exit 101

python3 - "$TEST_TMUX" <<'PY'
import os
import select
import subprocess
import sys
import time

server = [sys.argv[1], "-Lfallback%d" % os.getpid(), "-f/dev/null"]

def run(*args):
    return subprocess.run(server + list(args), check=True,
        stdout=subprocess.PIPE, timeout=10).stdout

def wait(fd, what, done):
    end = time.monotonic() + 10
    while not done():
        assert time.monotonic() < end, what
        if fd is not None and select.select([fd], [], [], .01)[0]:
            os.read(fd, 65536)
        else:
            time.sleep(.01)

def check(term, format, want):
    run("set-option", "-gu", "@got")
    run("bind-key", "-n", "F1", "set-option", "-gF", "@got", format)
    pid, fd = os.forkpty()
    if pid == 0:
        os.environ["TERM"] = term
        os.environ.pop("COLORTERM", None)
        os.execv(server[0], server + ["attach-session"])
    wait(fd, "no client", lambda: run("list-clients").strip() != b"")
    os.write(fd, b"\033OP")
    wait(fd, "no key", lambda: run("show-options", "-gqv", "@got") != b"")
    got = run("show-options", "-gqv", "@got").rstrip(b"\n")
    assert got == want, (term, format, want, got)
    run("detach-client", "-s", "main")
    wait(fd, "no detach", lambda: run("list-clients").strip() == b"")
    os.waitpid(pid, 0)
    os.close(fd)

run("new-session", "-d", "-s", "main")
try:
    check("screen", "#{c/f:colour196}", b"\033[31m")
    check("screen", "#{c/b:#ff0000}", b"\033[41m")
    check("screen", "#{c/f:brightred}", b"\033[31m")
    check("xterm-16color", "#{c/f:colour196}", b"\033[91m")
    check("xterm-16color", "#{c/b:brightred}", b"\033[101m")
    check("xterm-256color", "#{c/f:colour196}", b"\033[38;5;196m")
finally:
    subprocess.run(server + ["kill-server"], stderr=subprocess.DEVNULL)
PY
