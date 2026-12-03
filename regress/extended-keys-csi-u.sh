#!/bin/sh

# With extended-keys-format csi-u, an extended key reaches the pane as
# ESC [ key ; modifier u (C-Enter is ESC [ 13 ; 5 u).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp) || exit 1
trap 'rm -f "$OUT"' 0

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX start \; set -g extended-keys always \; \
    set -g extended-keys-format csi-u \; \
    new -d -x80 -y24 "stty raw -echo; printf ready; cat > $OUT" || exit 1
i=0
until $TMUX capture-pane -p | grep -q ready; do
	[ "$i" -lt 50 ] || fail "the pane did not start"
	sleep 0.1
	i=$((i + 1))
done

$TMUX send-keys C-Enter
i=0
until [ -s "$OUT" ] && [ "$(od -An -c "$OUT" | tr -d ' \n')" = '033[13;5u' ]; do
	if [ "$i" -ge 30 ]; then
		fail "C-Enter sent '$(od -An -c "$OUT" | tr -d ' \n')', expected '033[13;5u'"
	fi
	sleep 0.1
	i=$((i + 1))
done

$TMUX kill-server 2>/dev/null
exit 0
