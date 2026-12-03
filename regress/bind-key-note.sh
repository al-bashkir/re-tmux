#!/bin/sh

# The keys < and > that open the window and pane menus have notes. A bind-key
# with only a key and no command changes the note if there is one, and sets the
# repeat flag if there is -r, but it keeps the note and the command otherwise.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d || exit 1

notes=$($TMUX list-keys -N)
echo "$notes" | grep -q '^C-b <  *Display window menu$' || fail "note of <: $notes"
echo "$notes" | grep -q '^C-b >  *Display pane menu$' || fail "note of >: $notes"

# Only -r: the note stays, the key repeats.
$TMUX bind -r '<' || exit 1
notes=$($TMUX list-keys -N)
echo "$notes" | grep -q '^C-b <  *Display window menu$' || fail "note after -r: $notes"
$TMUX list-keys -T prefix '<' | grep -q 'bind-key  *-r  *-T prefix  *<  *display-menu' || \
	fail "repeat: $($TMUX list-keys -T prefix '<')"

# A new note replaces the note.
$TMUX bind -N 'Other note' '<' || exit 1
notes=$($TMUX list-keys -N)
echo "$notes" | grep -q '^C-b <  *Other note$' || fail "new note: $notes"

$TMUX kill-server 2>/dev/null
exit 0
