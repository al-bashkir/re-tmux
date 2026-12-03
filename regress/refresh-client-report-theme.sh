#!/bin/sh

# A colour report for a pane from a control client (refresh-client -r) that
# changes the background of the pane changes the theme of the pane, and the
# pane that asked for theme updates (mode 2031) is told once for each real
# change (tmux f06d930445, GitHub issue 5246).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
OUT=$DIR/out
SIZES=$DIR/sizes
trap "rm -rf $DIR; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }
size() { wc -c <"$OUT" | tr -d ' '; }
report() { printf "refresh-client -r '%%0:\033]11;rgb:%s\033\\\\'\n" "$1"; }
want() {
	[ "$(sed -n "s/^$1 //p" "$SIZES")" = "$2" ] ||
		fail "$1: want $2 bytes: $(cat "$SIZES" | tr '\n' ' ')"
}

$TMUX new -d -x40 -y10 -s Y "stty raw -echo; printf '\033[?2031h'; cat >$OUT" || exit 1
$TMUX new-window -d 'sleep 100' || exit 1

(
	sleep 1
	echo "start $(size)" >>"$SIZES"
	report ffff/ffff/ffff
	sleep 1
	echo "white $(size)" >>"$SIZES"
	report 0000/0000/0000
	sleep 1
	echo "black $(size)" >>"$SIZES"
	# Another dark colour is the same theme: no report.
	report 0100/0100/0100
	sleep 1
	echo "dark $(size)" >>"$SIZES"
	report ffff/ffff/ffff
	sleep 1
	echo "light $(size)" >>"$SIZES"
) | $TMUX -C attach -t Y >/dev/null 2>&1

start=$(sed -n 's/^start //p' "$SIZES")
[ -n "$start" ] || fail "no sizes"
want white $((start + 9))
want black $((start + 18))
want dark $((start + 18))
want light $((start + 27))

exit 0
