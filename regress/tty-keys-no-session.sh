#!/bin/sh

# A client with a terminal that has no session (its session was killed and
# detach-on-destroy is off, so the client waits to exit) discards the keys that
# arrive, focus events included, and the server goes on (tmux c7aabb296b
# "Discard keys if there is no session"). The terminal is a small python
# program on a pty that sends focus events all the time and kills the session
# of the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v python3 >/dev/null 2>&1 || { echo "no python3: skipped"; exit 0; }

DIR=$(mktemp -d) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

cat >"$DIR/term.py" <<'EOF'
import os, pty, select, subprocess, sys, time

# term.py KILL-COMMAND COMMAND...: run COMMAND on a pty, send focus events all
# the time and run KILL-COMMAND (a command line) after a second.
kill = sys.argv[1].split()
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[2], sys.argv[2:])
# A write that finds the pty full must not block: the client may be gone.
os.set_blocking(fd, False)
start = time.time()
killed = False
while time.time() < start + 4:
    if select.select([fd], [], [], 0.001)[0]:
        try:
            if not os.read(fd, 65536):
                break
        except BlockingIOError:
            pass
        except OSError:
            break
    if time.time() > start + 1:
        try:
            os.write(fd, b"\033[I\033[O" * 100)
        except BlockingIOError:
            pass
        except OSError:
            break
        if not killed:
            subprocess.Popen(kill)
            killed = True
EOF

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g detach-on-destroy off || exit 1
$TMUX set -s exit-empty off || exit 1
env TERM=xterm-256color python3 -I "$DIR/term.py" "$TEST_TMUX -Ltest kill-session" \
    $TEST_TMUX -f/dev/null -Ltest attach >/dev/null 2>&1 &
sleep 6

[ "$($TMUX show -sv exit-empty 2>&1)" = off ] || fail "the server does not answer"

$TMUX kill-server 2>/dev/null
exit 0
