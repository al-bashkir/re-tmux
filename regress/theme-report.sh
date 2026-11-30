#!/bin/sh

# A pane can ask for the theme with CSI ? 996 n (the reply is CSI ? 997 ; 1 n
# for a dark and 2 for a light background, taken from window-style), query
# mode 2031 with DECRQM, and subscribe to theme changes with CSI ? 2031 h.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# Run $1 in a pane, which reads $2 bytes of its input into $OUT as hex.
reply() {
	: >"$OUT"
	$TMUX new-window -d "stty raw -echo; $1; dd bs=1 count=$2 2>/dev/null | od -An -tx1 >$OUT" || exit 1
}
got() { sleep 1; tr -d '\n' <"$OUT" | sed 's/^ //'; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1

$TMUX set -g window-style bg=black || exit 1
reply "printf '\033[?996n'" 9
[ "$(got)" = "1b 5b 3f 39 39 37 3b 31 6e" ] || fail "dark: '$(got)'"

$TMUX set -g window-style bg=white || exit 1
reply "printf '\033[?996n'" 9
[ "$(got)" = "1b 5b 3f 39 39 37 3b 32 6e" ] || fail "light: '$(got)'"

# Without a background colour the theme is not known, so there is no reply.
$TMUX set -g window-style default || exit 1
reply "printf '\033[?996n\033[?2031\$p'" 11
[ "$(got)" = "1b 5b 3f 32 30 33 31 3b 32 24 79" ] || fail "unknown: '$(got)'"

# The pane gets the new theme when it has subscribed and the theme changes.
$TMUX set -g window-style bg=white || exit 1
: >"$OUT"
$TMUX new-window -d "stty raw -echo; printf '\033[?2031h'; cat >$OUT" || exit 1
sleep 1
$TMUX set -g window-style bg=black || exit 1
sleep 1
$TMUX kill-server 2>/dev/null
[ "$(tail -c 9 "$OUT" | od -An -tx1 | tr -d '\n' | sed 's/^ //')" = "1b 5b 3f 39 39 37 3b 31 6e" ] ||
	{ od -c "$OUT"; echo "update"; exit 1; }
exit 0
