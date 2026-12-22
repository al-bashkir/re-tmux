#!/bin/sh

# Fails on tmux 3.8 on purpose: it turns the mouse modes off and on to draw a forced-wide cell.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)

DIR=$(test_tmpdir) || exit 1
TMUX_TMPDIR=$DIR
export TMUX_TMPDIR

INNER="$TEST_TMUX -Li$$ -f/dev/null"
OUTER="$TEST_TMUX -Lo$$ -f/dev/null"

cleanup()
{
	stop_server $OUTER || exit 1
	stop_server $INNER || exit 1
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A heart, then the variation selector that makes it wide. An alternate screen
# that had a synchronized update is not batched, so each cell is drawn at once.
$INNER new-session -d -s inner -x 40 -y 8 \
    "printf '\033[?1049h\033[?2026h\033[?2026l'; \
     while [ ! -e '$DIR/go' ]; do sleep 0.05; done; \
     printf 'a\342\235\244'; sleep 0.2; printf '\357\270\217z'; sleep 100" ||
    exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -g mouse on || exit 1
$INNER set-option -s variation-selector-always-wide on || exit 1
$OUTER new-session -d -s outer -x 40 -y 8 'sleep 100' || exit 1
$OUTER set-option -g status off || exit 1
$OUTER respawn-pane -k -t outer:0.0 \
    "env TERM=xterm-256color $TEST_TMUX -Li$$ -f/dev/null -u attach" || exit 1
wait_for_clients 1 $INNER || exit 1
# The client has set the mouse modes.
wait_for_output 1 $OUTER display-message -p -t outer:0.0 '#{mouse_any_flag}' ||
    exit 1

$OUTER pipe-pane -O -t outer:0.0 "cat >'$DIR/stream'" || exit 1
: >"$DIR/go"
# The reset around the wide cell comes before the next cell.
wait_for_text z cat "$DIR/stream" || exit 1
$OUTER pipe-pane -t outer:0.0 || exit 1

if grep -Fq -e "$(printf '\033[?1006l')" -e "$(printf '\033[?1000l')" \
    "$DIR/stream"; then
	fail 'mouse modes were reset'
fi
exit 0
