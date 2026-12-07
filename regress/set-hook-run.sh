#!/bin/sh

# set-hook: -g sets a global hook, -a appends at the next index, NAME[N] sets
# one index, -u removes one index or the whole hook, and -R runs the hook now
# (all its indexes, in order, also a user hook that starts with @; a name with
# an index and a hook that is not set run nothing). A bad name, an empty
# value, a bad command and a wrong number of arguments are errors.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# hooks NAME: the global hook with its indexes.
hooks() { $TMUX show-hooks -g "$1" | tr '\n' '|'; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

# Set, append, an index, remove one index, remove all.
$TMUX set-hook -g after-new-window 'set -g @a 1' || fail "set-hook failed"
want "set" "$(hooks after-new-window)" 'after-new-window[0] set-option -g @a 1|'
$TMUX set-hook -ga after-new-window 'set -g @b 2' || fail "set-hook -a failed"
want "-a" "$(hooks after-new-window)" 'after-new-window[0] set-option -g @a 1|after-new-window[1] set-option -g @b 2|'
$TMUX set-hook -g 'after-new-window[5]' 'set -g @c 3' || fail "set-hook [5] failed"
want "[5]" "$(hooks after-new-window)" 'after-new-window[0] set-option -g @a 1|after-new-window[1] set-option -g @b 2|after-new-window[5] set-option -g @c 3|'
$TMUX new-window -d -t s1: || fail "new-window failed"
want "run: @a" "$($TMUX show-options -gv @a)" 1
want "run: @b" "$($TMUX show-options -gv @b)" 2
want "run: @c" "$($TMUX show-options -gv @c)" 3
$TMUX set-hook -gu 'after-new-window[1]' || fail "set-hook -u [1] failed"
want "-u index" "$(hooks after-new-window)" 'after-new-window[0] set-option -g @a 1|after-new-window[5] set-option -g @c 3|'
$TMUX set-hook -gu after-new-window || fail "set-hook -u failed"
want "-u" "$(hooks after-new-window)" 'after-new-window|'

# -R runs all the indexes in order; a name with an index runs nothing.
$TMUX set-hook -g after-split-window 'set -ag @x a' || fail "set-hook failed"
$TMUX set-hook -ga after-split-window 'set -ag @x b' || fail "set-hook -a failed"
$TMUX set-hook -gR 'after-split-window[1]' || fail "set-hook -R [1] failed"
want "-R index" "$($TMUX show-options -gqv @x)" ""
$TMUX set-hook -gR after-split-window || fail "set-hook -R failed"
want "-R" "$($TMUX show-options -gv @x)" ab
$TMUX set-hook -gR after-split-window || fail "set-hook -R again failed"
want "-R again" "$($TMUX show-options -gv @x)" abab

# -R of a hook that is not set, or of a name that is not a hook, runs nothing.
$TMUX set-hook -gR after-new-pane || fail "set-hook -R of an empty hook failed"
$TMUX set-hook -gR nosuch-hook || fail "set-hook -R of a bad name failed"
want "-R without name" "$(err set-hook -gR)" "missing argument"

# A user hook: -R runs it (the output goes to the client), and a hook with
# more than one command runs them in order.
$TMUX set-hook -g @e 'display-message -p "ran"' || fail "set-hook @e failed"
want "-R @e" "$($TMUX set-hook -gR @e)" ran
$TMUX set-hook -g @f 'set -g @fcount 1 ; set -ag @fcount 2' || fail "set-hook @f failed"
$TMUX set-hook -gR @f || fail "set-hook -R @f failed"
want "-R @f" "$($TMUX show-options -gv @fcount)" 12
want "show-hooks @e" "$($TMUX show-hooks -g @e)" '@e "display-message -p \"ran\""'
$TMUX set-hook -gu @e || fail "set-hook -u @e failed"
want "-u @e" "$(err show-hooks -g @e)" "invalid option: @e"

# A hook of the pane and of the window.
$TMUX set-hook -p -t s1:0.0 pane-died 'set -g @p 1' || fail "set-hook -p failed"
want "-p" "$($TMUX show-hooks -p -t s1:0.0)" 'pane-died[0] set-option -g @p 1'
$TMUX set-hook -gR -t s1:0.0 pane-died || fail "set-hook -R pane-died failed"
want "-p run" "$($TMUX show-options -gv @p)" 1

# Errors.
want "bad name" "$(err set-hook -g bogus x)" "invalid option: bogus"
want "bad name -u" "$(err set-hook -gu nosuch)" "invalid option: nosuch"
want "empty value" "$(err set-hook -g after-new-window)" "empty value"
want "bad command" "$(err set-hook -g after-new-window 'bad command here')" "unknown command: bad"
want "hook is unchanged" "$(hooks after-new-window)" 'after-new-window|'
want "arguments" "$(err set-hook -g after-new-window a b)" "command set-hook: too many arguments (need at most 2)"
want "no argument" "$(err set-hook)" "missing argument"
want "bad flag" "$(err set-hook -x)" "command set-hook: unknown flag -x"

exit 0
