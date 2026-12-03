#!/bin/sh

. ./regress-common.inc

# The application escape key mode of mintty (\E[?7727h and \E[?7727l) is the
# appesc terminal feature (tmux 15a7944576 "Add a feature for mintty's
# application escape"): a terminal that answers the extended device attributes
# request with "mintty " has it, and tmux sets and resets the mode for that
# terminal only. The terminal is a small python program on a pty, so nothing
# else answers the request first; it writes what the client sends to a file.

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
import os, pty, select, sys, time

# term.py FILE REPLY COMMAND...: REPLY is sent to the client after a second
# (nothing if it is "-"); everything the client writes goes to FILE.
out = open(sys.argv[1], "wb")
reply = sys.argv[2]
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[3], sys.argv[3:])
end = time.time() + 8
sent = reply == "-"
start = time.time()
while time.time() < end:
    if select.select([fd], [], [], 0.1)[0]:
        try:
            data = os.read(fd, 4096)
        except OSError:
            break
        if not data:
            break
        out.write(data)
    if not sent and time.time() > start + 1:
        os.write(fd, reply.encode().decode("unicode_escape").encode("latin-1"))
        sent = True
out.close()
EOF

# A terminal that says it is mintty has the feature and the mode is set when it
# starts and reset when the client stops.
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
env TERM=xterm-256color python3 -I "$DIR/term.py" "$DIR/mintty.out" '\033P>|mintty 3.7.0\033\\' \
    $TEST_TMUX -f/dev/null -Ltest attach >/dev/null 2>&1 &
sleep 3
got=$($TMUX lsc -F '#{client_termfeatures}')
case ",$got," in *",appesc,"*) ;; *) fail "no appesc in: $got";; esac
stop_server $TMUX
sleep 3
grep -aq '\[?7727h' "$DIR/mintty.out" || fail "mintty: the mode was not set"
grep -aq '\[?7727l' "$DIR/mintty.out" || fail "mintty: the mode was not reset"

# Another terminal derived from the VT100 does not get the mode.
$TMUX new -d -x40 -y10 'sleep 100' || exit 1
env TERM=xterm-256color python3 -I "$DIR/term.py" "$DIR/xterm.out" - \
    $TEST_TMUX -f/dev/null -Ltest attach >/dev/null 2>&1 &
sleep 3
got=$($TMUX lsc -F '#{client_termfeatures}')
case ",$got," in *",appesc,"*) fail "appesc in: $got";; esac
$TMUX kill-server 2>/dev/null
sleep 3
[ -s "$DIR/xterm.out" ] || fail "xterm: no output"
grep -aq '\[?7727' "$DIR/xterm.out" && fail "xterm: the mode was set or reset"

exit 0
