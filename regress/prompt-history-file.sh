#!/bin/sh

# The history file: an absolute path or one under ~/, written when the server
# exits with the mode that the umask gives, through a symbolic link (the link
# stays); any other value of history-file does nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
HOME=$D
export HOME
TMUX="$TEST_TMUX -f$D/conf -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$D"; exit 1; }

# Start a server with the setting $1, add a line, stop it.
run() {
	echo "set -g history-file $1" >"$D/conf"
	$TMUX new -d -x60 -y10 cat || fail "new"
	# The history is loaded when the configuration is done.
	sleep 0.7
	$TMUX kill-server
	sleep 0.5
}
# The line of the history comes from the file that is loaded.
add() {
	printf 'command:%s\n' "$1" >"$2"
}

# An absolute path: the file is rewritten from the history that it had.
add one "$D/abs"
chmod 666 "$D/abs"
( umask 077; run "$D/abs" )
grep -q '^command:one$' "$D/abs" || fail "absolute path: '$(cat "$D/abs")'"
[ "$(stat -c %a "$D/abs")" = 666 ] || fail "the mode of an old file is kept: $(stat -c %a "$D/abs")"

# A new file gets the mode of the umask.
rm -f "$D/new"
( umask 077; run "$D/new" )
[ -f "$D/new" ] || fail "no new file"
[ "$(stat -c %a "$D/new")" = 600 ] || fail "umask 077: $(stat -c %a "$D/new")"
rm -f "$D/new"
( umask 022; run "$D/new" )
[ "$(stat -c %a "$D/new")" = 644 ] || fail "umask 022: $(stat -c %a "$D/new")"

# A symbolic link is followed and stays a link.
add two "$D/target"
ln -s "$D/target" "$D/link"
run "$D/link"
[ -L "$D/link" ] || fail "the link is gone"
grep -q '^command:two$' "$D/target" || fail "the target of the link was not written"

# ~/ is the home directory.
add three "$D/home-file"
run "~/home-file"
grep -q '^command:three$' "$D/home-file" || fail "~/ file"

# Other values do nothing: a relative name, no slash after the tilde, nothing.
for v in rel "~x" "~" "''"; do
	rm -f "$D/rel" "$D/~x" "$D/~"
	( cd "$D" && run "$v" )
	[ -z "$(ls "$D" | grep -E '^(rel|~x|~)$')" ] || fail "'$v' wrote a file"
done

rm -rf "$D"
exit 0
