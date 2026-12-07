#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no list-saves or restore-save.
#
# list-saves shows the saved state of the server of the socket: state.json ("now"), the backups
# (newest first, numbered from 1) and state.json.bad. restore-save N puts backup N back as
# state.json and keeps the old state.json as the newest backup (without screen text, as the
# server writes backups), so the next start restores backup N. Both run in the client: they
# start no server and do not change a running one; restore-save refuses while a server answers
# (it would write over the restored state), but a stale socket file is no server.
# The programs in the panes are scripts of this test, run by their path, and the default shell
# is /bin/sh: no shell rc of the user runs. The test never writes under $HOME: XDG_STATE_HOME is
# in the temp directory.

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

printf 'set -g @persist on\nset -g default-shell /bin/sh\n' >"$D/conf"
cat >"$D/marker" <<'EOF2'
#!/bin/sh
printf 'saves-marker\n'
exec /bin/sleep 600
EOF2
chmod 755 "$D/marker" || exit 1

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX
	stop_server $TMUX3
	[ -n "$SOCK" ] && [ ! -S "$SOCK" ] && rm -f "$SOCK"
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/conf" "$D/marker" "$D/out" "$D/list" "$D/want.json" "$D/old.json" "$D"/tmux-*.log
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

# backup_file N: the file of backup N (1 is the newest).
backup_file() {
	ms=$(ls "$B" | sed -n 's/^state-\([0-9]*\)\.json$/\1/p' | sort -rn | sed -n "$1p")
	[ -n "$ms" ] && echo "$B/state-$ms.json"
}

SOCK=
stop_server $TMUX
stop_server $TMUX3

# A backup with the session one, then one with one and two; screen text in state.json.
$TMUX new -d -x80 -y24 -s one "$D/marker" || fail "new one failed"
SOCK=$($TMUX display -p '#{socket_path}')
PID=$($TMUX display -p '#{pid}')
SD="$D/state/retmux/$(key "$SOCK")"
S="$SD/state.json"
B="$SD/snapshots"
wait_until "no backup" '[ -n "$(ls "$B" 2>/dev/null)" ]'
$TMUX new -d -s two "$D/marker" || fail "new two failed"
wait_until "two is not in state.json" 'grep -qF "\"two\"" "$S" 2>/dev/null'
wait_until "no backup has two" 'grep -lqF "\"two\"" "$B"/state-*.json 2>/dev/null'
wait_until "no text in state.json" 'grep -qF "\"text\"" "$S"'

# list-saves of a running server.
$TMUX list-saves >"$D/list" 2>&1 || fail "list-saves failed: $(cat "$D/list")"
[ "$(sed -n 1p "$D/list")" = "Server $SOCK: running" ] || fail "line 1 is '$(sed -n 1p "$D/list")'"
sed -n 2p "$D/list" | grep -q '^State: ' || fail "line 2 is '$(sed -n 2p "$D/list")'"
grep -q '^#    Saved' "$D/list" || fail "no header: $(cat "$D/list")"
grep -q '^now .*  one, two$' "$D/list" || fail "no row for state.json: $(cat "$D/list")"
grep -Eq '^[0-9]+ .*  one, two$' "$D/list" || fail "no backup row with one, two: $(cat "$D/list")"
grep -Eq '^[0-9]+ .*  one$' "$D/list" || fail "no backup row with one: $(cat "$D/list")"
[ "$(tail -n1 "$D/list")" = "Go back to a backup: retmux kill-server, then retmux restore-save N." ] ||
	fail "last line is '$(tail -n1 "$D/list")'"
[ "$($TMUX display -p '#{pid}')" = "$PID" ] || fail "the server changed"
[ "$($TMUX ls -F '#{session_name}' | tr '\n' ' ')" = "one two " ] || fail "the sessions changed"
$TMUX list-saves extra >"$D/out" 2>&1 && fail "list-saves took an argument"

# restore-save refuses while the server runs (the server writes state.json itself, so only the
# answer is checked here).
$TMUX restore-save 1 >"$D/out" 2>&1 && fail "restore-save worked while the server runs"
grep -q 'the server is running' "$D/out" || fail "running: '$(cat "$D/out")'"

stop_server $TMUX
cp "$S" "$D/old.json" || fail "no state.json"
for n in 0 x 99 "1 2" ""; do
	# shellcheck disable=SC2086
	$TMUX restore-save $n >"$D/out" 2>&1 && fail "restore-save '$n' worked"
	cmp -s "$S" "$D/old.json" || fail "restore-save '$n' changed state.json"
done

# The backup with only one, restored over a stale socket file (no server answers on it).
$TMUX list-saves >"$D/list" 2>&1 || fail "list-saves failed: $(cat "$D/list")"
N=$(grep -E '^[0-9]+ .*  one$' "$D/list" | sed -n '1s/ .*//p')
[ -n "$N" ] || fail "no backup row with one: $(cat "$D/list")"
F=$(backup_file "$N") || fail "no file for backup $N"
cp "$F" "$D/want.json" || fail "cp failed"
# The stopped server leaves its socket file, which no server answers on; else make one.
[ -e "$SOCK" ] || : >"$SOCK"
$TMUX restore-save "$N" >"$D/out" 2>&1 || fail "restore-save $N failed: $(cat "$D/out")"
grep -q "^state.json is now backup $N from " "$D/out" || fail "restore-save said '$(cat "$D/out")'"
cmp -s "$S" "$D/want.json" || fail "state.json is not backup $N"
F=$(backup_file 1)
grep -qF '"two"' "$F" || fail "the newest backup is not the old state: $(cat "$F")"
grep -qF '"text"' "$F" && fail "the newest backup has screen text"
$TMUX list-saves >"$D/list" 2>&1 || fail "list-saves failed: $(cat "$D/list")"
[ "$(sed -n 1p "$D/list")" = "Server $SOCK: not running" ] || fail "line 1 is '$(sed -n 1p "$D/list")'"
grep -q '^1 .*  one, two$' "$D/list" || fail "backup 1 is not the old state: $(cat "$D/list")"
rm -f "$SOCK"

# The next start restores backup N.
$TMUX start-server || fail "start-server failed"
wait_until "no session one after the start" '$TMUX has-session -t one 2>/dev/null'
[ "$($TMUX ls -F '#{session_name}' | tr '\n' ' ')" = "one " ] ||
	fail "the sessions are '$($TMUX ls -F '#{session_name}' | tr '\n' ' ')'"

# A backup that does not decode is not put back.
stop_server $TMUX
cp "$S" "$D/old.json" || fail "no state.json"
printf '{' >"$(backup_file 1)"
$TMUX restore-save 1 >"$D/out" 2>&1 && fail "restore-save of a bad backup worked"
cmp -s "$S" "$D/old.json" || fail "restore-save of a bad backup changed state.json"

# A socket with no state: a message, status 0, and no server.
out=$($TMUX3 list-saves 2>&1) || fail "list-saves of test3 failed: $out"
[ "$out" = "No saved state for ${SOCK%/*}/test3." ] || fail "test3: '$out'"
$TMUX3 has-session 2>/dev/null && fail "list-saves started a server"

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
