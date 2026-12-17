#!/bin/sh

# The prefix string of list-keys (-P) keeps its bytes, also when they are not
# valid UTF-8 (here 0x80 and 0xe9): in the notes of -N (the whole output
# is compared with the output for a prefix of ASCII bytes), and in the
# format key_prefix.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	rm -rf "$D"
	exit 1
}

$TMUX new -d -x80 -y24 -s a 'sleep 100' || fail "new"

for bad in "$(printf 'a\200b')" "$(printf 'c\351d')"; do
	# The notes: the prefix goes before the key of each binding of the prefix table.
	$TMUX list-keys -N -P "$bad" >"$D/out" 2>&1 || fail "-N"
	$TMUX list-keys -N -P "XYZ" >"$D/ascii" 2>&1 || fail "-N ascii"
	# Same text with the bytes in place of XYZ, line by line.
	LC_ALL=C awk -v p="$bad" '{ gsub(/XYZ/, p); print }' "$D/ascii" >"$D/want"
	[ -s "$D/want" ] || fail "no output"
	cmp -s "$D/out" "$D/want" || fail "-N -P: '$(od -c <"$D/out" | head -4)'"

	# The format.
	$TMUX list-keys -T prefix -F '#{key_prefix}|#{key_string}' -P "$bad" "?" >"$D/out" 2>&1 || fail "-F"
	printf '%s|?\n' "$bad" >"$D/want"
	cmp -s "$D/out" "$D/want" || fail "-F: '$(od -c <"$D/out" | head -4)'"
done

$TMUX kill-server 2>/dev/null
rm -rf "$D"
exit 0
