#!/bin/sh

# All hyperlinks of all panes share one limit of 5000: when the 5000th link
# is added, the oldest link of any pane is deleted, and its text stays with no
# link. This is what tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for PANE TEXT: wait up to 30 seconds until the pane shows TEXT.
wait_for() {
	i=0
	while [ $i -lt 300 ]; do
		$TMUX capturep -p -t "$1" | grep -q "$2" && return 0
		i=$((i + 1))
		sleep 0.1
	done
	return 1
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g history-limit 20000
OSC=$(printf '\033]8;;')
ST=$(printf '\033\\')

# Pane A has one link, which is the oldest of all.
$TMUX new-window -d -n a "printf '\033]8;;http://a/\033\\\\linkA\033]8;;\033\\\\\\n'; sleep 100" || fail "new-window a"
wait_for a linkA || fail "pane a did not show its text"
out=$($TMUX capturep -pe -t a | head -1)
[ "$out" = "${OSC}http://a/${ST}linkA${OSC}${ST}" ] || fail "pane a before: '$out'"

# Pane B adds 5000 links, one on each line.
$TMUX new-window -d -n b "i=0; while [ \$i -lt 5000 ]; do printf '\033]8;;http://b/%d\033\\\\L%d\033]8;;\033\\\\\\n' \$i \$i; i=\$((i + 1)); done; echo DONE; sleep 100" || fail "new-window b"
wait_for b DONE || fail "pane b did not finish"

# The oldest link (pane A) went when the 5000th link was added, and the first link of pane B
# went with the next one. The links after them stay.
out=$($TMUX capturep -pe -t a | head -1)
[ "$out" = "linkA" ] || fail "pane a after: '$out'"
out=$($TMUX capturep -pe -S - -E - -t b | grep -a -e '^L0$' -e 'L0'"$OSC" -e 'L1'"$OSC" -e 'L4999'"$OSC" | tr '\033' E)
want=$(printf '%s\n' "L0" "E]8;;http://b/1E\\L1E]8;;E\\" "E]8;;http://b/4999E\\L4999E]8;;E\\")
[ "$out" = "$want" ] || fail "pane b after: got '$out', want '$want'"

$TMUX kill-server 2>/dev/null
exit 0
