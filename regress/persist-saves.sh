#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no list-saves.
#
# list-saves shows the saved state of the server of the socket: state.json ("now"), the backups
# (newest first, numbered from 1) and state.json.bad. It runs in the client: it starts no server
# and does not change a running one.
# The test never writes under $HOME: XDG_STATE_HOME is in the temp directory.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f $D/conf -Ltest"
TMUX3="$TEST_TMUX -f $D/conf -Ltest3"
. ./regress-common.inc

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
RETMUX_TEST_PERSIST_BACKUP_MS=50
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS RETMUX_TEST_PERSIST_BACKUP_MS

# What is in the real state directories of test sockets (keys that end in _test, _test2 and so
# on) before the test: it must be the same after it. Other keys can belong to a live server.
REAL="${HOME:-/nonexistent}/.local/state/retmux"
before=$(ls -laR "$REAL"/*_test* 2>&1)

printf 'set -g @persist on\n' >"$D/conf"

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX
	stop_server $TMUX3
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/conf" "$D/out" "$D"/tmux-*.log
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

stop_server $TMUX
stop_server $TMUX3

# A backup with the session one, then one with one and two.
$TMUX new -d -x80 -y24 -s one || fail "new one failed"
SOCK=$($TMUX display -p '#{socket_path}')
PID=$($TMUX display -p '#{pid}')
SD="$D/state/retmux/$(key "$SOCK")"
S="$SD/state.json"
B="$SD/snapshots"
wait_until "no backup" '[ -n "$(ls "$B" 2>/dev/null)" ]'
$TMUX new -d -s two || fail "new two failed"
wait_until "two is not in state.json" 'grep -qF "\"two\"" "$S" 2>/dev/null'
wait_until "no backup has two" 'grep -lqF "\"two\"" "$B"/state-*.json 2>/dev/null'

$TMUX list-saves >"$D/out" 2>&1 || fail "list-saves failed: $(cat "$D/out")"
[ "$(sed -n 1p "$D/out")" = "Server $SOCK: running" ] || fail "line 1 is '$(sed -n 1p "$D/out")'"
sed -n 2p "$D/out" | grep -q '^State: ' || fail "line 2 is '$(sed -n 2p "$D/out")'"
grep -q '^#    Saved' "$D/out" || fail "no header: $(cat "$D/out")"
grep -q '^now .*  one, two$' "$D/out" || fail "no row for state.json: $(cat "$D/out")"
grep -Eq '^[0-9]+ .*  one, two$' "$D/out" || fail "no backup row with one, two: $(cat "$D/out")"
grep -Eq '^[0-9]+ .*  one$' "$D/out" || fail "no backup row with one: $(cat "$D/out")"
[ "$(tail -n1 "$D/out")" = "Go back to a backup: retmux kill-server, then retmux restore-save N." ] ||
	fail "last line is '$(tail -n1 "$D/out")'"
[ "$($TMUX display -p '#{pid}')" = "$PID" ] || fail "the server changed"
[ "$($TMUX ls -F '#{session_name}' | tr '\n' ' ')" = "one two " ] || fail "the sessions changed"
$TMUX list-saves extra >"$D/out" 2>&1 && fail "list-saves took an argument"

# A socket with no state: a message, status 0, and no server.
out=$($TMUX3 list-saves 2>&1) || fail "list-saves of test3 failed: $out"
[ "$out" = "No saved state for ${SOCK%/*}/test3." ] || fail "test3: '$out'"
$TMUX3 has-session 2>/dev/null && fail "list-saves started a server"

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
