#!/bin/sh

# The path of source-file keeps its bytes. A file or a glob with a name that is
# not valid UTF-8 is found, and the errors, the line of an error of a command
# of the file and #{current_file} show the name with its bytes as they are, as
# tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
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

# want WHAT COMMAND TEXT: the output of the command (the standard output and
# the error) must be TEXT, and TEXT has the bytes as they are (the output is
# compared as bytes).
want()
{
	what=$1
	text=$2
	shift 2
	want=$(printf '%s\n' "$text" | od -An -c)
	out=$("$@" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "$what: got '$out', want '$want'"
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
cd "$OUT" || fail "cd failed"

for byte in '\200' '\351'; do
	bad=$(printf "f${byte}g")

	echo 'set -g @loaded yes' >"$OUT/ok$bad.conf"
	printf 'bogus\n' >"$OUT/parse$bad.conf"
	printf 'display-message -p "[#{current_file}]"\n' >"$OUT/cur$bad.conf"

	# The file is found by its absolute path, by a glob, and by a relative path.
	$TMUX set-option -gu @loaded
	$TMUX source-file "$OUT/ok$bad.conf" || fail "absolute path with $byte"
	want "absolute" yes $TMUX show-options -gqv @loaded
	$TMUX set-option -gu @loaded
	$TMUX source-file "$OUT/ok*.conf" || fail "glob with $byte"
	want "glob" yes $TMUX show-options -gqv @loaded
	$TMUX set-option -gu @loaded
	$TMUX source-file "ok$bad.conf" || fail "relative path with $byte"
	want "relative" yes $TMUX show-options -gqv @loaded

	# The errors have the path as it is.
	want "missing" "No such file or directory: $OUT/no$bad.conf" \
		$TMUX source-file "$OUT/no$bad.conf"
	want "no match" "No such file or directory: $OUT/no$bad*" \
		$TMUX source-file "$OUT/no$bad*"
	want "missing, -n" "No such file or directory: $OUT/no$bad.conf" \
		$TMUX source-file -n "$OUT/no$bad.conf"
	want "parse error" "$OUT/parse$bad.conf:1: unknown command: bogus" \
		$TMUX source-file "$OUT/parse$bad.conf"
	want "current_file" "[$OUT/cur$bad.conf]" $TMUX source-file "$OUT/cur$bad.conf"
done

exit 0
