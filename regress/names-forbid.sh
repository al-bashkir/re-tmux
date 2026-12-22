#!/bin/sh

# A window name or a session name with : or . is allowed again (tmux
# 65a032b205): the commands accept it and so do the escape sequences of a
# program in the pane. Only a name with a control character is refused, with an
# error that names it, and then nothing is changed. An empty name is allowed
# (see names-empty.sh).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1
# The first session is renamed to x:y, which is not a target: use its id.
SID=$($TMUX display -p '#{session_id}')

$TMUX rename-window 'a:b' || fail "rename-window a:b"
check "$($TMUX display -p '#W')" 'a:b' "rename-window a:b"
$TMUX rename-window 'a.b' || fail "rename-window a.b"
check "$($TMUX display -p '#W')" 'a.b' "rename-window a.b"
$TMUX new-window -d -n 'c:d.e' 'sleep 100' || fail "new-window -n c:d.e"
$TMUX new-session -d -s n1 -n 'f.g:h' 'sleep 100' || fail "new-session -n f.g:h"
$TMUX rename-session -t s1 'x:y' || fail "rename-session x:y"
$TMUX new-session -d -s 'p.q' -n pw 'sleep 100' || fail "new-session -s p.q"
check "$($TMUX list-sessions -F '#S' | sort | paste -sd,)" 'n1,p.q,x:y' "sessions"
check "$($TMUX list-windows -a -F '#S/#W' | sort | paste -sd,)" 'n1/f.g:h,p.q/pw,x:y/a.b,x:y/c:d.e' "windows"

# break-pane -n takes the same names.
$TMUX split-window -d -t n1: 'sleep 100' || fail "split-window"
$TMUX break-pane -d -n 'b:c.d' -s n1:.1 -t n1: || fail "break-pane -n b:c.d"
check "$($TMUX list-windows -t n1 -F '#W' | paste -sd,)" 'f.g:h,b:c.d' "break-pane -n"

# A name from an escape sequence of a program (OSC 2 title, ESC k name) is kept.
$TMUX set -g allow-set-title on || exit 1
$TMUX set -g allow-rename on || exit 1
tty=$($TMUX display -p -t "$SID" '#{pane_tty}')
printf '\033]2;t:i.t\007\033kk:k.f\033\\' >"$tty"
i=0
while [ $i -lt 50 ]; do
	got=$($TMUX display -p -t "$SID" '#{pane_title}|#W')
	[ "$got" = 't:i.t|k:k.f' ] && break
	sleep 0.1
	i=$((i + 1))
done
check "$got" 't:i.t|k:k.f' "title and window name from a program"

# A name with a control character other than a tab or a newline is refused;
# nothing is changed. The client prints it as _ unless the locale is UTF-8.
cr=$(printf '\r')
out=$($TMUX rename-window -t "$SID" "a${cr}b" 2>&1) && fail "rename-window with a CR: not refused"
case "$out" in "invalid window name: a_b"|"invalid window name: a${cr}b") ;; *) fail "rename-window with a CR: '$out'";; esac
out=$($TMUX rename-session -t "$SID" "a${cr}b" 2>&1) && fail "rename-session with a CR: not refused"
case "$out" in "invalid session name: a_b"|"invalid session name: a${cr}b") ;; *) fail "rename-session with a CR: '$out'";; esac
check "$($TMUX list-sessions -F '#S' | sort | paste -sd,)" 'n1,p.q,x:y' "sessions after the refusals"

$TMUX kill-server 2>/dev/null
exit 0
