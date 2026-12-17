#!/bin/sh

. ./regress-common.inc

# The formats of the screen of a pane: the cursor, the history, the alternate
# screen, the terminal modes (insert, keypad, mouse, bracketed paste,
# synchronized output, private modes) and the character under the cursor.
# Then the formats of a mouse click in a pane: the pane, the word and the line,
# in a pane and in copy mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# want NAME EXPECTED FORMAT TARGET: check a format of a pane.
want() {
	got=$($TMUX display -p -t "$4" "$3")
	[ "$got" = "$2" ] || fail "$1: '$got', expected '$2'"
}

# wait_for NAME EXPECTED FORMAT TARGET: like want, but wait for the value.
wait_for() {
	n=0
	while [ "$($TMUX display -p -t "$4" "$3")" != "$2" ]; do
		[ $n -lt 100 ] || fail "$1: '$($TMUX display -p -t "$4" "$3")', expected '$2'"
		sleep 0.1
		n=$((n + 1))
	done
}

# A pane that prints what a test gives it and waits: the shell reads a line
# and runs it with printf.
$TMUX new -d -x40 -y10 -s main "while read -r l; do eval \"\$l\"; done" || exit 1
$TMUX set -g history-limit 50 || exit 1
p=main:0.0

want cursor_x 0 '#{cursor_x}' $p
want cursor_y 0 '#{cursor_y}' $p
want cursor_flag 1 '#{cursor_flag}' $p
want cursor_shape default '#{cursor_shape}' $p
want cursor_very_visible 0 '#{cursor_very_visible}' $p
want cursor_blinking 0 '#{cursor_blinking}' $p
want history_limit 50 '#{history_limit}' $p
want history_size 0 '#{history_size}' $p
want alternate_on 0 '#{alternate_on}' $p
want alternate_saved_x 4294967295 '#{alternate_saved_x}' $p
want insert_flag 0 '#{insert_flag}' $p
want keypad_flag 0 '#{keypad_flag}' $p
want keypad_cursor_flag 0 '#{keypad_cursor_flag}' $p
want mouse_all_flag 0 '#{mouse_all_flag}' $p
want mouse_any_flag 0 '#{mouse_any_flag}' $p
want mouse_button_flag 0 '#{mouse_button_flag}' $p
want mouse_sgr_flag 0 '#{mouse_sgr_flag}' $p
want mouse_standard_flag 0 '#{mouse_standard_flag}' $p
want mouse_utf8_flag 0 '#{mouse_utf8_flag}' $p
want bracket_paste_flag 0 '#{bracket_paste_flag}' $p
want synchronized_output_flag 0 '#{synchronized_output_flag}' $p
want private_modes '7,25' '#{pane_private_modes}' $p
want scroll_region_upper 0 '#{scroll_region_upper}' $p
want history_added 0 '#{history_added}' $p
want history_collected 0 '#{history_collected}' $p
want history_bytes "$($TMUX display -p -t $p '#{history_bytes}')" '#{history_bytes}' $p
case $($TMUX display -p -t $p '#{history_all_bytes}') in
*,*,*,*,*,*) ;;
*) fail "history_all_bytes" ;;
esac

# Send a line to the pane and wait until its output shows.
run() {
	$TMUX send-keys -t $p "$1" Enter || exit 1
}

# The cursor and the character under it.
run "printf 'ab\\303\\251cd\\033[1;3H'"
wait_for cursor_x 2 '#{cursor_x}' $p
want cursor_y 0 '#{cursor_y}' $p
wait_for cursor_character "$($TMUX display -p -t $p '#{cursor_character}')" '#{cursor_character}' $p

# The modes: insert, keypad, application cursor, mouse, bracketed paste, sync.
run "printf '\\033[4h\\033=\\033[?1h\\033[?1000h\\033[?1006h\\033[?2004h\\033[?2026h'"
wait_for insert_flag 1 '#{insert_flag}' $p
want keypad_flag 1 '#{keypad_flag}' $p
want keypad_cursor_flag 1 '#{keypad_cursor_flag}' $p
want mouse_standard_flag 1 '#{mouse_standard_flag}' $p
want mouse_sgr_flag 1 '#{mouse_sgr_flag}' $p
want mouse_any_flag 1 '#{mouse_any_flag}' $p
want mouse_all_flag 0 '#{mouse_all_flag}' $p
want bracket_paste_flag 1 '#{bracket_paste_flag}' $p
want synchronized_output_flag 1 '#{synchronized_output_flag}' $p
want private_modes '1,7,25,1000,1006,2004,2026' '#{pane_private_modes}' $p
run "printf '\\033[4l\\033>\\033[?1l\\033[?1000l\\033[?1002h\\033[?1005h\\033[?2004l\\033[?2026l'"
wait_for mouse_button_flag 1 '#{mouse_button_flag}' $p
want insert_flag 0 '#{insert_flag}' $p
want keypad_flag 0 '#{keypad_flag}' $p
want mouse_standard_flag 0 '#{mouse_standard_flag}' $p
want mouse_utf8_flag 1 '#{mouse_utf8_flag}' $p
run "printf '\\033[?1002l\\033[?1003h'"
wait_for mouse_all_flag 1 '#{mouse_all_flag}' $p
run "printf '\\033[?1003l\\033[?1005l'"
wait_for mouse_any_flag 0 '#{mouse_any_flag}' $p

# The cursor style, colour and visibility.
run "printf '\\033[5 q\\033]12;red\\033\\\\\\033[?12h'"
wait_for cursor_shape bar '#{cursor_shape}' $p
want cursor_blinking 1 '#{cursor_blinking}' $p
want cursor_colour '#ff0000' '#{cursor_colour}' $p
run "printf '\\033[?25l'"
wait_for cursor_flag 0 '#{cursor_flag}' $p
run "printf '\\033[?25h\\033[3 q'"
wait_for cursor_shape underline '#{cursor_shape}' $p

# The history: lines that scroll off.
run "i=0; while [ \$i -lt 30 ]; do printf 'line %s\\n' \$i; i=\$((i + 1)); done"
wait_for history_size 1 '#{?#{>=:#{history_size},22},1,0}' $p
want history_added "$($TMUX display -p -t $p '#{history_added}')" '#{history_added}' $p
case $($TMUX display -p -t $p '#{history_generation}') in
'' | *[!0-9]*) fail "history_generation" ;;
esac
case $($TMUX display -p -t $p '#{history_bytes}') in
'' | *[!0-9]*) fail "history_bytes" ;;
esac

# The alternate screen.
run "printf '\\033[3;4H\\033[?1049h'"
wait_for alternate_on 1 '#{alternate_on}' $p
want alternate_saved_x 3 '#{alternate_saved_x}' $p
want alternate_saved_y 2 '#{alternate_saved_y}' $p
run "printf '\\033[?1049l'"
wait_for alternate_on 0 '#{alternate_on}' $p

# A click in the pane, and in copy mode.
$TMUX new-window -d -t main:1 "printf 'hello world\\n  second line here\\n'; cat" || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDown1Pane set -gF @r '#{mouse_pane}:#{mouse_x}:#{mouse_y}:#{mouse_word}:#{mouse_line}' || exit 1
$TMUX bind -T copy-mode MouseDown1Pane set -gF @r '#{mouse_pane}:#{mouse_x}:#{mouse_y}:#{mouse_word}:#{mouse_line}' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	[ $n -lt 200 ] || fail "no client"
	sleep 0.05
	n=$((n + 1))
done
$TMUX select-window -t main:1 || exit 1
n=0
until $TMUX2 capture-pane -p | grep -q 'hello world'; do
	[ $n -lt 100 ] || fail "the pane was not drawn"
	sleep 0.1
	n=$((n + 1))
done
click()
{
	sleep 0.5
	$TMUX set -gu @r
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"
	i=0
	while [ $i -lt 50 ]; do
		[ -n "$($TMUX show -gqv @r)" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "no click at $1,$2"
}
rwant() { [ "$($TMUX show -gqv @r)" = "$1" ] || fail "$2: '$($TMUX show -gqv @r)', expected '$1'"; }
click 8 1
rwant "%1:7:0:world:hello world" "click in word"
click 4 2
rwant "%1:3:1:second:  second line here" "click in the second line"
$TMUX copy-mode -t main:1.0 || exit 1
click 8 1
rwant "%1:7:0:world:hello world" "click in word in copy mode"
click 10 2
rwant "%1:9:1:line:  second line here" "click in the second line in copy mode"

stop_server $TMUX2
stop_server $TMUX
exit 0
