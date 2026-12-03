#!/bin/sh

# The style attribute set-default replaces the default colours of the rest of
# the format (what the style "default" gives) with the current ones.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The status line of the inner server, as the outer server has it, with the
# escape characters made visible.
status() { $TMUX2 capture-pane -pe | tail -1 | cat -v; }
# Set the first status format and wait for the redraw.
format() { $TMUX set -g 'status-format[0]' "$1" || exit 1; $TMUX refresh-client -S; sleep 1; }

$TMUX new -d -x40 -y5 cat || exit 1
$TMUX set -g status-style 'bg=black' || exit 1
$TMUX2 new -d -x40 -y5 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Without set-default the style default is the default colour: C is default.
format '#[fg=green]A#[fg=blue]B#[default]C'
case "$(status)" in
*'^[[34mB^[[39mC'*) ;;
*) fail "without set-default: $(status)" ;;
esac

# With set-default the style default is green: C is green.
format '#[fg=green]#[set-default]A#[fg=blue]B#[default]C'
case "$(status)" in
*'^[[34mB^[[32mC'*) ;;
*) fail "with set-default: $(status)" ;;
esac

# The attribute is shown back by the options.
$TMUX set -g message-style 'fg=red,set-default' || exit 1
[ "$($TMUX show -gv message-style)" = "fg=red,set-default" ] || fail "show: $($TMUX show -gv message-style)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
