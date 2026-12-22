#!/bin/sh

# Fails on tmux 3.8 on purpose: the emacs table has two more search prompts
# The prompts of copy mode (search, jump, goto line, repeat count) are pane
# prompts: the default bindings give command-prompt the flag -P, and the
# default message-style leaves out the fill for the prompts of a pane or a mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1

for t in copy-mode copy-mode-vi; do
	n=$($TMUX list-keys -T $t | grep -c 'command-prompt')
	# The flags are printed together: -P, -1P, -NP, -iP.
	p=$($TMUX list-keys -T $t | grep -c 'command-prompt -[A-Za-z0-9]*P')
	# The emacs table also has the two regex incremental searches.
	w=16
	[ $t = copy-mode ] && w=18
	[ "$n" = $w ] || fail "$t: $n bindings with command-prompt, want $w"
	[ "$p" = $w ] || fail "$t: $p bindings with -P, want $w"
done
# The bindings of the prefix table are prompts of the client.
$TMUX list-keys -T prefix | grep 'command-prompt' | grep -q 'command-prompt -[A-Za-z0-9]*P' && fail "prefix binding with -P"

want='bg=yellow,fg=black,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=yellow}'
# (3.8 later names the colours of the themes: themeyellow.)
got=$($TMUX show -gv message-style | sed 's/theme//g')
[ "$got" = "$want" ] || fail "message-style: '$got'"

$TMUX kill-server 2>/dev/null
exit 0
