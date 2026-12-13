#!/bin/sh

# The usage text and the errors of the options carry the short name of argv[0]
# (the name after the last "/"), as in tmux 3.8: "usage: x ..." and
# "x: unknown option -- Z" for a program run as x. The output must be the same
# as the output of the system tmux 3.8 run through the same names.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OTHER=$(command -v tmux) || exit 0
case "$($OTHER -V)" in
"tmux 3.8"*) ;;
*) exit 0 ;;
esac

TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"' 0 1 15
fail() { echo "$1"; exit 1; }

mine=$(readlink -f "$TEST_TMUX")
other=$(readlink -f "$OTHER")
mkdir "$TMP/mine" "$TMP/other" || exit 1

# run DIR NAME ARGUMENT...: the status, then the output of both streams.
run()
{
	dir=$1 name=$2
	shift 2
	"$dir/$name" "$@" 2>&1 </dev/null
	echo "status $?"
}

for name in x tmux retmux averyverylongprogramname 'a b'; do
	ln -s "$mine" "$TMP/mine/$name" || exit 1
	ln -s "$other" "$TMP/other/$name" || exit 1
	for arg in -h -Z -L --version; do
		want=$(run "$TMP/other" "$name" $arg)
		got=$(run "$TMP/mine" "$name" $arg)
		[ "$got" = "$want" ] || fail "run as '$name' with $arg: got
$got
want
$want"
	done
	# The name is the part after the last "/", also when it is run with a path
	# that has a directory part.
	want=$(cd "$TMP/other" && run . "$name" -h)
	got=$(cd "$TMP/mine" && run . "$name" -h)
	[ "$got" = "$want" ] || fail "run as './$name' with -h: got
$got
want
$want"
done

exit 0
