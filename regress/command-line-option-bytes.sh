#!/bin/sh

# The message for an unknown option has the byte of the option as it is, also when the byte is not
# ASCII (tmux 3.8 writes it with %c): no change to UTF-8. The usage follows, and the exit status
# is 1.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
trap 'rm -rf "$TMP"' 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME ARGUMENT BYTE: the option ARGUMENT gives "unknown option -- BYTE" (BYTE is the
# first byte of the unknown option).
check()
{
	"$TEST_TMUX" "$2" >"$TMP/out" 2>"$TMP/err" </dev/null
	rc=$?
	[ "$rc" = 1 ] || fail "$1: exit status $rc"
	[ -s "$TMP/out" ] && fail "$1: output on stdout"
	# The first line of the error, without the program name.
	head -n 1 "$TMP/err" | LC_ALL=C sed -e 's/^[^ :]*: //' >"$TMP/line"
	printf 'unknown option -- %s\n' "$3" >"$TMP/want"
	cmp -s "$TMP/want" "$TMP/line" || fail "$1: got '$(cat -v "$TMP/line")', want '$(cat -v "$TMP/want")'"
	[ "$(grep -c '^usage: ' "$TMP/err")" = 1 ] || fail "$1: no usage: $(cat -v "$TMP/err")"
}

check 351 "-$(printf '\351')" "$(printf '\351')"
check 200 "-$(printf '\200')" "$(printf '\200')"
# The first byte of a UTF-8 character is an option of its own.
check utf8 "-$(printf '\303\251')" "$(printf '\303')"
check 377 "-$(printf '\377')" "$(printf '\377')"
check c0 "-$(printf '\001')" "$(printf '\001')"
check del "-$(printf '\177')" "$(printf '\177')"
# After a known option.
check after-known "-2$(printf '\351')" "$(printf '\351')"
check ascii -Z Z
exit 0
