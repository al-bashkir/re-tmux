#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 searches for the end of the match for ever.

# copy-mode: a search match that covers the whole grid has no end to move to.
# The search must stop, with and without wrap, forwards and backwards.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

. ./regress-common.inc

# A pane of 3 lines of 20 columns that one wrapped line fills, without history.
$TMUX new-session -d -x 20 -y 3 \
    'printf "%060d" 0 | tr 0 a; exec sleep 100' \; \
    set -g status off \; set -g window-size manual || exit 1
PID=$($TMUX display -p '#{pid}')

fail() {
	echo "$1" >&2
	# A server that searches for ever does not answer kill-server.
	kill -9 "$PID" 2>/dev/null
	exit 1
}

last_line() { $TMUX capture-pane -p -S 2 -E 2; }
wait_for_output aaaaaaaaaaaaaaaaaaaa last_line || fail "no output"

for wrap in on off; do
	$TMUX set -gw wrap-search $wrap || fail "set wrap-search"
	for search in search-backward search-forward; do
		for text in 'a+' '.*'; do
			$TMUX copy-mode || fail "copy-mode"
			for command in "$search" search-again search-reverse; do
				if [ "$command" = "$search" ]; then
					timeout 5 $TMUX send -X "$command" "$text"
				else
					timeout 5 $TMUX send -X "$command"
				fi || fail "wrap $wrap: $command $text did not end"
			done
			$TMUX send -X cancel || fail "cancel"
		done
	done
done
$TMUX kill-server 2>/dev/null
exit 0
