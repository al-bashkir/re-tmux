#!/bin/sh

# A client inside a pane asks the outer server for Kitty graphics. The query
# does not become the title of the pane, and no key of the client is lost,
# also M-_, which starts as the reply does.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

# wait_for command text: until the output of the command holds the text.
wait_for() {
	i=0
	while ! eval "$1" | grep -qF -- "$2"; do
		i=$((i + 1))
		[ "$i" -lt 100 ] || fail "no '$2' from: $1"
		sleep 0.1
	done
}

$TMUX new -d -x80 -y24 'stty raw -echo; printf ready; exec cat -v' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y24 'sleep 60' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g allow-set-title on || exit 1
$TMUX2 respawn-window -k "env -u TMUX TERM=xterm-256color $TMUX attach" ||
	exit 1
$TMUX2 select-pane -T outer || exit 1
wait_for '$TMUX2 capture-pane -p' ready

$TMUX2 send-keys abc M-_ def || fail "send-keys"
wait_for '$TMUX capture-pane -p' 'abc^[_def'
title=$($TMUX2 display-message -p '#{pane_title}')
[ "$title" = outer ] || fail "the title is '$title'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
