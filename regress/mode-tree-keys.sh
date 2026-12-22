#!/bin/sh

# Fails on tmux 3.8 on purpose: the targets of a tree mode have the session ID
# The keys of the tree modes (choose-tree and switch-mode) that no other script
# ran: expand and collapse the current item and all items (Right, Left, +, -,
# l, h, M-+, M--), tag and untag (t, T, C-t), the command for the tagged or the
# current items (:), a search with n and N, the key of an item, and the mouse:
# a click, a double click, the wheel and a click in the preview of choose-tree,
# a click, a double click and the wheel in switch-mode.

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

# Session a has the windows a1, a2 and a3, session b the windows b1 and b2.
# Each pane has the title x, so that the lines do not hold the host name.
$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session a failed"
$TMUX new-window -d -t a: -n a2 cat || fail "new-window a2 failed"
$TMUX new-window -d -t a: -n a3 cat || fail "new-window a3 failed"
$TMUX new-session -d -s b -n b1 cat || fail "new-session b failed"
$TMUX new-window -d -t b: -n b2 cat || fail "new-window b2 failed"
for p in $($TMUX list-panes -a -F '#{pane_id}'); do
	$TMUX select-pane -t "$p" -T x || fail "select-pane failed"
done
$TMUX set -g status off || fail "set status failed"
$TMUX set -g mouse on || fail "set mouse failed"
$TMUX set -g window-size manual || fail "set window-size failed"
$TMUX set -g @picked '' || fail "set @picked failed"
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

# keys KEY...: send keys to the client. text TEXT: send the text as it is.
# mouse SEQUENCE: send mouse events (SGR); they come in one write. A click that
# comes within 300 ms of an earlier one is a double click (the time is fixed in
# the server): wait before the events, so that the click of an earlier step is
# forgotten.
keys() { $TMUX2 send-keys -t "$OUTER" "$@" || fail "send-keys failed"; }
text() { $TMUX2 send-keys -t "$OUTER" -l "$1" || fail "send-keys -l failed"; }
mouse()
{
	sleep 0.4
	$TMUX2 send-keys -t "$OUTER" -l "$(printf "$1")" || fail "send-keys -l failed"
}

# top N: the first N rows of the outer screen, with no space at the end.
top() { $TMUX2 capture-pane -p -t "$OUTER" | sed -e 's/ *$//' | head -n "$1"; }

# screen NAME ROW...: wait (at most 5 s) until the first rows of the screen are
# the rows given.
screen()
{
	name=$1
	shift
	want=$(printf '%s\n' "$@")
	n=0
	while [ "$(top $#)" != "$want" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: the screen is
$(top $#)
want
$want"
		sleep 0.1
	done
}

# lastrow: the last row of the outer screen that has text.
lastrow() { $TMUX2 capture-pane -p -t "$OUTER" | sed -e 's/ *$//' | grep -v '^$' | tail -n 1; }

# picked WHAT WANT: wait (at most 5 s) until the option @picked is WANT, and
# clear it.
picked()
{
	# The targets have the session IDs: a is $0 and b is $1.
	w=$(printf '%s\n' "$2" | sed 's/=a:/$0:/g; s/=b:/$1:/g')
	n=0
	while [ "$($TMUX show -gv @picked)" != "$w" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: picked '$($TMUX show -gv @picked)', want '$w'"
		sleep 0.1
	done
	$TMUX set -g @picked '' || fail "set @picked failed"
}

# tree [ARGS]: choose-tree with no preview (-N) and the command that appends
# the target to @picked.
tree()
{
	$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
	$TMUX choose-tree -N "$@" -t a:0 "set -ag @picked '%%,'" || fail "choose-tree failed"
	screen "choose-tree" \
		'(0)   - a: 3 windows (attached)' \
		'(1)   ├─→ - 0: a1*: "x"' \
		'(2)   │   └─→ 0: cat*: "x"' \
		'(3)   ├─→ - 1: a2: "x"' \
		'(4)   │   └─→ 0: cat*: "x"' \
		'(5)   └─→ - 2: a3: "x"' \
		'(6)       └─→ 0: cat*: "x"' \
		'(7)   - b: 2 windows' \
		'(8)   ├─→ - 0: b1*: "x"' \
		'(9)   │   └─→ 0: cat*: "x"' \
		'(M-a) └─→ - 1: b2: "x"' \
		'(M-b)     └─→ 0: cat*: "x"'
}
# enter: the key of the item that is current (the command runs for it).
enter() { keys Enter; }

# Collapse and expand: Left closes the item that is current, and on an item
# that is closed it goes to the parent and closes it; Right opens it, and on an
# open item it goes down; h, l, - and + are the same keys.
tree
keys g Left
screen "Left" \
	'(0) + a: 3 windows (attached)' \
	'(1) - b: 2 windows' \
	'(2) ├─→ - 0: b1*: "x"' \
	'(3) │   └─→ 0: cat*: "x"' \
	'(4) └─→ - 1: b2: "x"' \
	'(5)     └─→ 0: cat*: "x"'
keys Right
screen "Right" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"' \
	'(3)   ├─→ - 1: a2: "x"'
keys Down Left
screen "Down Left" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ + 0: a1*: "x"' \
	'(2)   ├─→ - 1: a2: "x"' \
	'(3)   │   └─→ 0: cat*: "x"' \
	'(4)   └─→ - 2: a3: "x"'
keys Left
screen "Left on a closed item" \
	'(0) + a: 3 windows (attached)' \
	'(1) - b: 2 windows' \
	'(2) ├─→ - 0: b1*: "x"'
keys M-+
screen "M-+" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ + 0: a1*: "x"' \
	'(2)   ├─→ - 1: a2: "x"' \
	'(3)   │   └─→ 0: cat*: "x"' \
	'(4)   └─→ - 2: a3: "x"' \
	'(5)       └─→ 0: cat*: "x"' \
	'(6)   - b: 2 windows' \
	'(7)   ├─→ - 0: b1*: "x"'
keys M--
screen "M--" \
	'(0) + a: 3 windows (attached)' \
	'(1) + b: 2 windows' \
	''
keys g l
screen "l" \
	'(0) - a: 3 windows (attached)' \
	'(1) ├─→ + 0: a1*: "x"' \
	'(2) ├─→ - 1: a2: "x"' \
	'(3) │   └─→ 0: cat*: "x"'
keys g -
screen "-" \
	'(0) + a: 3 windows (attached)' \
	'(1) + b: 2 windows' \
	''
keys +
screen "+" \
	'(0) - a: 3 windows (attached)' \
	'(1) ├─→ + 0: a1*: "x"' \
	'(2) ├─→ - 1: a2: "x"'
keys q

# Tags: t tags the item that is current (a star after the name) or untags it,
# and moves to the next row; tagging an item untags its parents and children;
# T untags all; C-t tags all the top items.
tree
keys g t
screen "t" \
	'(0)   - a*: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"'
keys Up t
screen "t again" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"'
keys t
screen "t on a window" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0*: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"'
keys t
screen "t on a pane" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0*: cat*: "x"'
keys g t
screen "t on the session of a tagged pane" \
	'(0)   - a*: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"'
keys Down t
screen "t on a pane of a tagged session" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0*: cat*: "x"'
keys T
screen "T" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"'
keys C-t
screen "C-t" \
	'(0)   - a*: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"' \
	'(3)   ├─→ - 1: a2: "x"' \
	'(4)   │   └─→ 0: cat*: "x"' \
	'(5)   └─→ - 2: a3: "x"' \
	'(6)       └─→ 0: cat*: "x"' \
	'(7)   - b*: 2 windows'
keys T
screen "T after C-t" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"' \
	'(3)   ├─→ - 1: a2: "x"' \
	'(4)   │   └─→ 0: cat*: "x"' \
	'(5)   └─→ - 2: a3: "x"' \
	'(6)       └─→ 0: cat*: "x"' \
	'(7)   - b: 2 windows'
keys q

# The command prompt: with no tags it runs for the current item, with tags
# for each of them, and the mode stays. %% is the target of the item.
tree
keys g :
n=0
while [ "$(lastrow)" != "(current)" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the prompt is '$(lastrow)'"
	sleep 0.1
done
text "set -ag @picked 'cur %%,'"
keys Enter
picked "command for the current item" "cur =a:,"
keys q
tree
keys g Down Down Down t Down Down Down Down t :
n=0
while [ "$(lastrow)" != "(2 tagged)" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the prompt is '$(lastrow)'"
	sleep 0.1
done
text "set -ag @picked 'tag %%,'"
keys Enter
picked "command for the tagged items" "tag =a:1.,tag =b:0.,"
screen "the mode stays, the tags too" \
	'(0)   - a: 3 windows (attached)' \
	'(1)   ├─→ - 0: a1*: "x"' \
	'(2)   │   └─→ 0: cat*: "x"' \
	'(3)   ├─→ - 1*: a2: "x"'
keys q

# A command that does not parse shows its error on the last row.
tree
keys :
text "nosuchcommand"
keys Enter
n=0
while [ "$(lastrow)" != "Unknown command: nosuchcommand" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the error is '$(lastrow)'"
	sleep 0.1
done
keys q

# The key of an item runs the command for it.
tree
keys 5
picked "the key 5" "=a:2.,"

# Search: / asks for the text and goes to the first match after the item that
# is current; n goes on, and N goes back, and both wrap; with no match nothing
# moves.
tree
keys /
text "b2"
keys Enter Enter
picked "search b2" "=b:1.,"
tree
keys G /
text "a"
keys Enter n Enter
picked "search a, n" "=a:0.,"
tree
keys g /
text "cat"
keys Enter n n Enter
picked "search cat, n n" "=a:2.%2,"
tree
keys G /
text "cat"
keys Enter N Enter
picked "search cat, N" "=b:1.%4,"
tree
keys G /
text "cat"
keys Enter N N Enter
picked "search cat, N N" "=b:0.%3,"
tree
keys G /
text "a3"
keys Enter N Enter
picked "search a3, N" "=a:2.,"
tree
keys G /
text "zzz"
keys Enter N Enter
picked "search zzz, N" "=b:1.%4,"

# The mouse in the list: a click makes a row current, a double click runs the
# command for it, the wheel does not move the current row, a click below the
# list or in the empty space does not either.
tree
mouse '\033[<0;10;4M\033[<0;10;4m'
enter
picked "click" "=a:1.,"
tree
mouse '\033[<65;10;4M\033[<65;10;4M\033[<65;10;4M'
enter
picked "wheel down" "=a:0.,"
tree
keys G
mouse '\033[<64;10;4M'
enter
picked "wheel up" "=b:1.%4,"
tree
mouse '\033[<0;10;6M\033[<0;10;6m\033[<0;10;6M\033[<0;10;6m'
picked "double click" "=a:2.,"
tree
mouse '\033[<0;10;20M\033[<0;10;20m'
enter
picked "click below the list" "=a:0.,"
tree
keys M--
mouse '\033[<0;10;10M\033[<0;10;10m'
enter
picked "click below the rows" "=b:,"
keys q

# The preview (the default): a click in it picks the window of the session, or
# the pane of the window, that is under the pointer.
# preview ROW COLUMN WANT: a click at the place with the first item (the
# session a) current.
preview()
{
	$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
	$TMUX choose-tree -t a:0 "set -ag @picked '%%,'" || fail "choose-tree failed"
	screen "choose-tree with a preview" '(0)   - a: 3 windows (attached)'
	keys g
	mouse "\\033[<0;$2;${1}M\\033[<0;$2;${1}m"
	picked "click at $2,$1" "$3"
}
preview 15 5 "=a:0.,"
preview 15 20 "=a:0.,"
preview 15 40 "=a:1.,"
preview 15 60 "=a:2.,"
preview 15 75 "=a:2.,"

# switch-mode with the five windows, one row each: a click makes a row
# current, a double click runs the command and leaves the mode, the wheel moves
# the current row and stops at the first and the last row, a click on an empty
# row does nothing.
# switchmode: a switch-mode with the rows WIN NAME.
switchmode()
{
	$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
	$TMUX switch-mode -w -F 'WIN #{window_name}' -t a:0 "set -ag @picked '%%,'" ||
		fail "switch-mode failed"
	screen "switch-mode" \
		'WIN a1' \
		'WIN a2' \
		'WIN a3' \
		'WIN b1' \
		'WIN b2'
}
switchmode
mouse '\033[<0;5;2M\033[<0;5;2m'
enter
picked "switch-mode click" "=a:1.,"
switchmode
mouse '\033[<0;5;4M\033[<0;5;4m\033[<0;5;4M\033[<0;5;4m'
picked "switch-mode double click" "=b:0.,"
switchmode
mouse '\033[<65;5;2M\033[<65;5;2M'
enter
picked "switch-mode wheel down" "=a:2.,"
switchmode
mouse '\033[<65;5;2M\033[<64;5;2M\033[<64;5;2M'
enter
picked "switch-mode wheel up" "=a:0.,"
switchmode
mouse '\033[<65;5;2M\033[<65;5;2M\033[<65;5;2M\033[<65;5;2M\033[<65;5;2M\033[<65;5;2M'
enter
picked "switch-mode wheel down at the end" "=b:1.,"
switchmode
mouse '\033[<0;5;12M\033[<0;5;12m'
enter
picked "switch-mode click on an empty row" "=a:0.,"
$TMUX copy-mode -q -t a:0 || fail "copy-mode -q failed"
$TMUX switch-mode -s -F 'SESSION #{session_name}' -t a:0 "set -ag @picked '%%,'" ||
	fail "switch-mode -s failed"
screen "switch-mode -s" 'SESSION a' 'SESSION b'
mouse '\033[<0;5;2M\033[<0;5;2m\033[<0;5;2M\033[<0;5;2m'
picked "switch-mode -s double click" "=b:,"

exit 0
