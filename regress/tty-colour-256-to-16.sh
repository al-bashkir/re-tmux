#!/bin/sh
# Fails on tmux 3.8 on purpose: the colours are reset before the line is cleared.

# A cell with a colour of the 256 colour palette is drawn to a terminal that has
# only 8 colours (TERM=ansi) with the nearest colour of the 8. The outer server
# reads what the client wrote, and its pane shows the colours of the cells.
# The override of clear makes tmux take the terminal for one that is not a
# VT100: the client does not ask the outer terminal what it can do, and the
# outer tmux does not tell it that it has 256 colours. The panes of tmux have
# COLORTERM=truecolor, which makes the client take the terminal for one with
# RGB colours: the client does not get it.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

fail()
{
	echo "$*" >&2
	exit 1
}

cleanup()
{
	$OUTER kill-server 2>/dev/null
	$INNER kill-server 2>/dev/null
}
trap cleanup 0 1 15

cleanup

# A: foreground 196 (bright red), B: foreground 4 (a colour of the 8, no
# change), C: foreground 15 (bright white) on background 21 (bright blue), D:
# foreground 244 (bright black) on background 235 (black), E: foreground 16 and
# background 16 (black on black).
$INNER new-session -d -s inner -x20 -y5 \
	"printf '\\033[38;5;196mA\\033[0m\\033[38;5;4mB\\033[0m\\033[38;5;15;48;5;21mC\\033[0m\\033[38;5;244;48;5;235mD\\033[0m\\033[38;5;16;48;5;16mE\\033[0m\\n'; exec sleep 100" || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -s terminal-overrides 'ansi:clear=\Ec' || exit 1

$OUTER new-session -d -s outer -x20 -y5 "env -u COLORTERM TERM=ansi $INNER attach-session -t inner" || exit 1
$OUTER set-option -g status off || exit 1

# The outer pane shows only what changes from cell to cell: A red (31), B blue
# (34), C white on blue (37, 44), D black background (40) with the foreground
# kept, E black foreground (30).
want='033[31mA033[34mB033[37m033[44mC033[40mD033[30mE033[39m033[49m\n'
i=0
while [ "$i" -lt 50 ]; do
	got=$($OUTER capture-pane -p -e -t outer | sed -n 1p | od -An -c | tr -d ' \n')
	[ "$got" = "$want" ] && break
	sleep 0.1
	i=$((i + 1))
done
[ "$i" -lt 50 ] || fail "the first line is '$got', not '$want'"

exit 0
