#!/bin/sh
# Fails on tmux 3.8 on purpose: WezTerm now gets overline and sync and no margins.
#
# A terminal that answers the extended device attributes request with
# "WezTerm " gets the default features of WezTerm, with overline and sync and
# without margins (tmux f2ae0579fc "Add overline and sync for WezTerm"). The
# terminal is a small python program on a pty, so nothing else answers the
# request first.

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

pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[1], sys.argv[1:])
end = time.time() + 6
sent = False
start = time.time()
while time.time() < end:
    if select.select([fd], [], [], 0.1)[0]:
        try:
            if not os.read(fd, 4096):
                break
        except OSError:
            break
    if not sent and time.time() > start + 1:
        os.write(fd, b"\033P>|WezTerm 20240203\033\\")
        sent = True
EOF

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
env TERM=xterm-256color python3 -I "$DIR/term.py" $TEST_TMUX -f/dev/null -Ltest attach >/dev/null 2>&1 &
sleep 3

got=$($TMUX lsc -F '#{client_termfeatures}')
for f in 256 RGB bpaste clipboard mouse strikethrough title ccolour cstyle extkeys focus hyperlinks \
    overline sync usstyle; do
	case ",$got," in *",$f,"*) ;; *) fail "no $f in: $got";; esac
done
case ",$got," in *",margins,"*) fail "margins in: $got";; esac

$TMUX kill-server 2>/dev/null
exit 0
