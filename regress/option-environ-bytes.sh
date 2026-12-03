#!/bin/sh

# An option value or an environment variable keeps its bytes when they are not
# valid UTF-8: set-option, set-environment and what show-options,
# show-environment and display-message print. This is what tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check NAME WANT-PRINTF-FORMAT COMMAND...: the output must be the bytes.
check() {
	name=$1; want=$(printf "$2" | od -An -c); shift 2
	out=$("$@" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "$name: got '$out', want '$want'"
}

bad=$(printf 'a\377b')

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

$TMUX set -g @o "$bad" || fail "set @o"
check "show -gv @o" 'a\377b\n' $TMUX show -gv @o
check "show -g @o" '@o a\\377b\n' $TMUX show -g @o
check "display #{@o}" 'a\377b\n' $TMUX display -p '#{@o}'

$TMUX set -ga @o "$bad" || fail "set -a @o"
check "show -gv @o after -a" 'a\377ba\377b\n' $TMUX show -gv @o

$TMUX set -g status-left "$bad" || fail "set status-left"
check "show -gv status-left" 'a\377b\n' $TMUX show -gv status-left
$TMUX set -ga status-left "$bad" || fail "set -a status-left"
check "show -gv status-left after -a" 'a\377ba\377b\n' $TMUX show -gv status-left

$TMUX setenv -g E "$bad" || fail "setenv"
check "showenv -g E" 'E=a\377b\n' $TMUX showenv -g E
check "showenv -gs E" 'E="a\377b"; export E;\n' $TMUX showenv -gs E
check "display #{E}" 'a\377b\n' $TMUX display -p '#{E}'
$TMUX setenv -gh H "$bad" || fail "setenv -h"
check "showenv -gh H" 'H=a\377b\n' $TMUX showenv -gh H

# The text that a -F option expands keeps its bytes too.
$TMUX set -gF @p "x$bad" || fail "set -F"
check "show -gv @p" 'xa\377b\n' $TMUX show -gv @p
$TMUX setenv -gF F "x$bad" || fail "setenv -F"
check "showenv -g F" 'F=xa\377b\n' $TMUX showenv -g F

# A job gets a copy of the global environment.
tmp=$(mktemp) || exit 1
trap 'rm -f $tmp' 0
$TMUX run-shell "printf %s \"\$E\" >$tmp" || fail "run-shell"
out=$(od -An -c <$tmp)
want=$(printf 'a\377b' | od -An -c)
[ "$out" = "$want" ] || fail "job environment: got '$out', want '$want'"

# A control client gets the same bytes.
out=$(printf 'display -p "#{@o}"\n' | $TMUX -C attach 2>&1 | grep -a '^a' | od -An -c)
want=$(printf 'a\377ba\377b\n' | od -An -c)
[ "$out" = "$want" ] || fail "control display: got '$out', want '$want'"

$TMUX kill-server 2>/dev/null
exit 0
