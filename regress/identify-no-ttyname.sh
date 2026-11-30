#!/bin/sh

# A client that finishes identify without sending a tty name must not
# crash the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

command -v python3 >/dev/null || exit 0

$TMUX -f/dev/null new -d || exit 1
SOCK=$($TMUX display -p '#{socket_path}') || exit 1
python3 - "$SOCK" <<'PY' || exit 1
import os, socket, struct, sys, time
def msg(t, b=b""):
    return struct.pack("=IIII", t, 16 + len(b), 8, os.getpid()) + b
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
# MSG_IDENTIFY_CWD, MSG_IDENTIFY_CLIENTPID, MSG_IDENTIFY_DONE; no TTYNAME.
s.sendall(msg(108, b"/\0") + msg(107, struct.pack("=i", os.getpid())) + msg(106))
time.sleep(0.5)
PY
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
