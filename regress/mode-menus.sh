#!/bin/sh

# The menu of the tree modes (the right button, or the third one, of the
# mouse): the rows of the menu of choose-buffer, choose-client and
# customize-mode, and of the menu outside the list; a key of the menu and a
# click on a row run the item for the row that was clicked, Escape and a click
# outside close the menu, and the item Cancel leaves the mode.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX set -g mouse on || fail "set mouse failed"
$TMUX set -g window-size manual || fail "set window-size failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -n 1)
[ -n "$OUTER" ] || fail "no outer pane"

# keys KEY...: send keys to the client.
# mouse SEQUENCE: send mouse events (SGR) in one write. A click that comes
# within 300 ms of an earlier one is a double click (the time is fixed in the
# server): wait before the events.
keys() { $TMUX2 send-keys -t "$OUTER" "$@" || fail "send-keys failed"; }
mouse()
{
	sleep 0.4
	$TMUX2 send-keys -t "$OUTER" -l "$(printf "$1")" || fail "send-keys -l failed"
}

# screen: the outer screen, with no space at the end of a row.
screen() { $TMUX2 capture-pane -p -t "$OUTER" | sed -e 's/ *$//'; }

# shown NAME TEXT...: wait (at most 5 s) until each text is on the screen.
shown()
{
	name=$1
	shift
	for text in "$@"; do
		n=0
		while ! screen | grep -qF -e "$text"; do
			n=$((n + 1))
			[ $n -le 50 ] || fail "$name: no '$text' on the screen:
$(screen)"
			sleep 0.1
		done
	done
}

# gone NAME TEXT: wait (at most 5 s) until the text is not on the screen.
gone()
{
	n=0
	while screen | grep -qF -e "$2"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: '$2' is on the screen:
$(screen)"
		sleep 0.1
	done
}

# buffers WHAT WANT: wait (at most 5 s) until the buffer names are WANT.
buffers()
{
	n=0
	while [ "$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: the buffers are '$($TMUX list-buffers -F '#{buffer_name}' | tr '\n' ' ')', want '$2'"
		sleep 0.1
	done
}

# mode WHAT WANT: wait (at most 5 s) until pane_in_mode is WANT.
mode()
{
	n=0
	while [ "$($TMUX display-message -p -t a:0 '#{pane_in_mode}')" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: pane_in_mode is not $2"
		sleep 0.1
	done
}

# choose-buffer with the buffers one, three and two (in this order), one row
# each: a click of the third button opens the menu of the row.
bufmode()
{
	$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
	for name in one two three; do
		$TMUX set-buffer -b $name "$name text" || fail "set-buffer failed"
	done
	$TMUX choose-buffer -t a:0 -O name -F '#{buffer_name}' || fail "choose-buffer failed"
	shown "choose-buffer" '(0) one' '(1) three' '(2) two'
}
bufmode
mouse '\033[<2;10;2M\033[<2;10;2m'
shown "buffer menu" \
	'┌───────three───────┐' \
	'│ Paste         (p) │' \
	'│ Paste Tagged  (P) │' \
	'│ Tag           (t) │' \
	'│ Tag None      (T) │' \
	'│ Delete        (d) │' \
	'│ Delete Tagged (D) │' \
	'│ Cancel        (q) │'
# A click on the row Delete (row 10): the buffer of the row that was clicked.
mouse '\033[<0;5;10M\033[<0;5;10m'
buffers "Delete by a click" "two one "
gone "the menu closes" "Delete Tagged"
shown "the list after Delete" '(0) one' '(1) two'

# A key of the menu: t tags the row, D deletes the tagged rows.
mouse '\033[<2;10;1M\033[<2;10;1m'
shown "menu of one" '┌────────one────────┐'
keys t
gone "the menu closes after t" "Delete Tagged"
shown "tagged" '(0) one*'
mouse '\033[<2;10;1M\033[<2;10;1m'
keys D
buffers "Delete Tagged" "two "

# Escape and a click outside the menu close it; the mode stays.
bufmode
mouse '\033[<2;10;2M\033[<2;10;2m'
shown "menu" '│ Cancel        (q) │'
keys Escape
gone "Escape closes the menu" "Delete Tagged"
mode "after Escape" 1
mouse '\033[<2;10;2M\033[<2;10;2m'
shown "menu again" '│ Cancel        (q) │'
mouse '\033[<0;70;20M\033[<0;70;20m'
gone "a click outside closes the menu" "Delete Tagged"
mode "after a click outside" 1
buffers "no buffer is deleted" "three two one "

# Cancel (the key q of the menu) leaves the mode.
mouse '\033[<2;10;2M\033[<2;10;2m'
shown "menu" '│ Cancel        (q) │'
keys q
mode "Cancel" 0

# The menu outside the list (the empty space of the mode, here in the preview)
# scrolls the preview and has Cancel; the items of the row are not in it.
bufmode
mouse '\033[<2;10;22M\033[<2;10;22m'
shown "menu outside" \
	'│ Scroll Left  (<) │' \
	'│ Scroll Right (>) │' \
	'│ Cancel       (q) │'
! screen | grep -qF -e 'Delete Tagged' || fail "the menu outside has the items of a row"
keys q
mode "Cancel outside" 0

# customize-mode: the menu of a row has Select, Edit and Expand; a click on
# Expand opens the row.
$TMUX customize-mode -t a:0 || fail "customize-mode failed"
shown "customize-mode" '(0)   + Server Options' '(1)   + Session Options'
mouse '\033[<2;10;2M\033[<2;10;2m'
shown "customize menu" \
	'┌──Session Options─┐' \
	'│ Select   (Enter) │' \
	'│ Edit         (e) │' \
	'│ Expand   (Right) │' \
	'│ Tag          (t) │' \
	'│ Tag None     (T) │' \
	'│ Changed Only (C) │' \
	'│ Cancel       (q) │'
mouse '\033[<0;5;5M\033[<0;5;5m'
gone "the menu closes" "Changed Only"
shown "Expand" '(1)   - Session Options'
keys q
mode "customize-mode left" 0

# choose-client: the menu of a client has Detach; the key d detaches it.
$TMUX choose-client -t a:0 || fail "choose-client failed"
shown "choose-client" '(0) /dev/'
mouse '\033[<2;10;1M\033[<2;10;1m'
shown "client menu" \
	'│ Detach        (d) │' \
	'│ Detach Tagged (D) │' \
	'│ Tag           (t) │' \
	'│ Tag None      (T) │' \
	'│ Cancel        (q) │'
keys d
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 0 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client was not detached"
	sleep 0.1
done

exit 0
