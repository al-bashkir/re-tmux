#!/bin/sh

# The name of a user option keeps its bytes that are not valid UTF-8 (here \200
# and \351) in the output of show-options and show-hooks, in the formats, and
# in the order of the list: the names sort by their bytes, and two names that
# differ in such a byte are two options. This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

dump() { printf %s "$1" | od -c | head -6; }

# is WANT COMMAND...: the output of the command is WANT.
is()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$*: got '$(dump "$got")', want '$(dump "$want")'"
}

# lis WANT COMMAND...: the lines of the output of the command that start with
# @n are WANT.
lis()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1 | grep -a '^@n')
	[ "$got" = "$want" ] || fail "$*: got '$(dump "$got")', want '$(dump "$want")'"
}

$TMUX new-session -d -x 80 -y 24 -s s1 sleep 100 || fail "new-session failed"

a=$(printf 'x\200y')
e=$(printf 'x\351y')
nl='
'

# One name: shown with its bytes, as one line, in each scope.
$TMUX set -g "@n$a" 1 || fail "set failed"
is "@n$a 1" show -g "@n$a"
is "@n$a=1" show -g -F '#{option_name}=#{option_value}' "@n$a"
lis "@n$a 1" show -g
$TMUX set -gu "@n$a"
$TMUX set -w "@n$a" w || fail "set -w failed"
is "@n$a w" show -w "@n$a"
lis "@n$a w" show -w
$TMUX set -wu "@n$a"
$TMUX set -p "@n$a" p || fail "set -p failed"
is "@n$a p" show -p "@n$a"
lis "@n$a p" show -p
$TMUX set -pu "@n$a"
$TMUX set "@n$a" s || fail "set in the session failed"
is "@n$a s" show "@n$a"
lis "@n$a s" show
$TMUX set -u "@n$a"
$TMUX set -s "@n$a" srv || fail "set -s failed"
is "@n$a srv" show -s "@n$a"
lis "@n$a srv" show -s
$TMUX set -su "@n$a"

# The name of an option that is set in the parent shows with * for -A.
$TMUX set -g "@n$a" g
is "@n$a* g" show -A "@n$a"
$TMUX set -gu "@n$a"

# Two names that differ in a byte that is not UTF-8 are two options, and they
# sort by their bytes: after ASCII names that have the same start, \200 before
# \351.
$TMUX set -g "@n$e" two || fail "set @n$e failed"
$TMUX set -g "@n$a" one || fail "set @n$a failed"
$TMUX set -g "@nxz" z
$TMUX set -g "@nx~" t
$TMUX set -g "@n" n
is one show -gv "@n$a"
is two show -gv "@n$e"
lis "@n n${nl}@nxz z${nl}@nx~ t${nl}@n$a one${nl}@n$e two" show -g
got=$($TMUX show -g -F '#{option_name}=#{option_value}' | grep -a '^@n' |
	tr '\n' '|')
want="@n=n|@nxz=z|@nx~=t|@n$a=one|@n$e=two|"
[ "$got" = "$want" ] || fail "list -F: got '$(dump "$got")'"

# In a format the name is found by its bytes, and a name that is not set is
# empty.
is one display -p "#{@n$a}"
is two display -p "#{@n$e}"
$TMUX set -gu "@n$a"
is "[][two]" display -p "[#{@n$a}][#{@n$e}]"
is "no yes" display -p "#{?@n$a,yes,no} #{?@n$e,yes,no}"
$TMUX set -gu "@n$e"

# A hook of a user name: show-options leaves it out, show-hooks lists it, and
# the name keeps its bytes.
$TMUX set-hook -g "@h$a" 'display -p one' || fail "set-hook failed"
$TMUX set-hook -g "@h$e" 'display -p two' || fail "set-hook failed"
got=$($TMUX show-hooks -g | grep -a '^@h')
want="@h$a \"display -p one\"${nl}@h$e \"display -p two\""
[ "$got" = "$want" ] || fail "show-hooks: got '$(dump "$got")'"
is "@h$e \"display -p two\"" show-hooks -g "@h$e"
is "@h$e|display -p two" show-hooks -g -F '#{option_name}|#{option_value}' "@h$e"
[ -z "$($TMUX show-options -g | grep -a '^@h')" ] ||
	fail "show-options lists a hook"

# A hook that is run by name: #{hook} has the bytes of the name.
$TMUX set-hook -g "@r$a" 'set -gF @fired "#{hook}"' || fail "set-hook failed"
$TMUX set-hook -g "@r$e" 'set -gF @fired "#{hook}"' || fail "set-hook failed"
$TMUX set-hook -R "@r$a" || fail "set-hook -R failed"
is "@r$a" show -gv @fired
$TMUX set-hook -E "@r$e" || fail "set-hook -E failed"
is "@r$e" show -gv @fired
$TMUX set -g @arg "@r$a"
$TMUX set -g @fired no
$TMUX set-hook -E '#{@arg}' || fail "set-hook -E with a format failed"
is "@r$a" show -gv @fired

exit 0
