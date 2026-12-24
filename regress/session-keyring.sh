#!/bin/sh

# Fails on tmux 3.8 on purpose: its server keeps the session keyring of the login session.
#
# On Linux the server should join a session keyring of its own, so it keeps
# working after the keyring of the login session is revoked, as pam_keyinit(8)
# does when that session ends. The keys of the old keyring and the user keyring
# should be linked into the new one.

PATH=/bin:/usr/bin
TERM=screen

[ "$(uname)" = Linux ] || exit 0
keyctl session - true >/dev/null 2>&1 || exit 0

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../target/debug/retmux)
OUT=$(mktemp -d)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -f "$OUT/login" "$OUT/key" "$OUT/pane" "$OUT/list" "$OUT/value"
	rmdir "$OUT"
}
trap cleanup 0 1 15

# Start the server from a login session with its own keyring and a key in it,
# then revoke that keyring.
keyctl session - sh -c "
	keyctl add user retmux-test secret @s >$OUT/key &&
	$TMUX new -d 'sleep 1000' &&
	keyctl id @s >$OUT/login &&
	keyctl revoke @s
" >/dev/null 2>&1 || fail "could not start server"
LOGIN=$(cat "$OUT/login")
KEY=$(cat "$OUT/key")

# A new pane should still have a usable keyring.
$TMUX new-window -d "
	keyctl id @s >$OUT/pane 2>&1
	keyctl rlist @s >$OUT/list 2>&1
	keyctl print $KEY >$OUT/value 2>&1
	$TMUX wait-for -S pane
" || fail "could not create pane"
$TMUX wait-for pane

KEYRING=$(cat "$OUT/pane")
case "$KEYRING" in
''|*[!0-9]*)
	fail "pane keyring not usable: $KEYRING"
	;;
esac
[ "$KEYRING" != "$LOGIN" ] || fail "pane has the login keyring"
grep -qw "$(keyctl id @u)" "$OUT/list" || fail "user keyring not linked"
grep -qw "$KEY" "$OUT/list" || fail "login key not linked: $(cat "$OUT/list")"
[ "$(cat "$OUT/value")" = secret ] ||
	fail "login key not readable: $(cat "$OUT/value")"

exit 0
