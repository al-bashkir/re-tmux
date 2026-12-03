#!/bin/sh

# tmux asks the terminal about synchronized output with DECRQM
# (ESC [ ? 2026 $ p) and turns the sync feature on when the reply says the
# mode exists (set, reset or permanently set: 1, 2, 3); a reply that says
# unknown or permanently reset (0, 4) does not (tmux e94fcd96f9 "Use DECRQM to
# detect mode 2026"). The terminal is a small python program on a pty, so
# nothing else answers the request first.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v python3 >/dev/null 2>&1 || { echo "no python3: skipped"; exit 0; }

DIR=$(mktemp -d) || exit 1
trap 'rm -rf "$DIR"; $TMUX kill-server 2>/dev/null' 0 1 15
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

cat >"$DIR/term.py" <<'EOF'
import os, pty, select, sys, time

status = sys.argv[1].encode()
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[2], sys.argv[2:])
end = time.time() + 6
seen = b""
sent = False
while time.time() < end:
    if select.select([fd], [], [], 0.1)[0]:
        try:
            data = os.read(fd, 4096)
        except OSError:
            break
        if not data:
            break
        seen += data
    if not sent and b"\033[?2026$p" in seen:
        os.write(fd, b"\033[?2026;" + status + b"$y")
        sent = True
# Print whether the request was seen, for the log of a failure.
sys.stderr.write("request seen: %s\n" % sent)
EOF

# features STATUS: the client features after the terminal answered DECRQM 2026
# with the status.
features() {
	# Wait for the old server to exit: until then it refuses new clients.
	pid=$($TMUX display -p '#{pid}' 2>/dev/null)
	$TMUX kill-server 2>/dev/null
	n=0
	while [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && [ $n -lt 100 ]; do
		sleep 0.1
		n=$((n + 1))
	done
	$TMUX new -d -x40 -y10 'sleep 100' || exit 1
	env TERM=xterm-256color python3 -I "$DIR/term.py" "$1" \
		$TEST_TMUX -f/dev/null -Ltest attach >/dev/null 2>"$DIR/err" &
	n=0
	while [ -z "$($TMUX lsc -F '#{client_termfeatures}' 2>/dev/null)" ]; do
		n=$((n + 1))
		[ $n -gt 50 ] && fail "no client"
		sleep 0.2
	done
	sleep 2
	$TMUX lsc -F '#{client_termfeatures}'
}

has() { case ",$1," in *",$2,"*) return 0;; esac; return 1; }

for status in 1 2 3; do
	got=$(features $status)
	has "$got" sync || fail "no sync after DECRPM status $status: $got"
done
for status in 0 4; do
	got=$(features $status)
	has "$got" sync && fail "sync after DECRPM status $status: $got"
done

exit 0
