#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# What the saved state does at a stop, and the backups of it. A SIGTERM (kill-server) writes
# nothing: state.json is the same file after it. When the server exits because its last session
# was closed (exit-empty), it writes the empty state before it exits, so the closed session does
# not come back; with exit-empty off the normal save writes the empty state. Backups: at most one
# per interval into snapshots/state-TIME.json, the newest 24 kept, and a backup holds no screen
# text (a text file that a restore by hand would put into the wrong pane).
# The programs in the panes are scripts of this test, run by their path (a shell can change PATH).
# The test never writes under $HOME: XDG_STATE_HOME is in the temp directory.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f $D/conf -Ltest"
TMUX2="$TEST_TMUX -f $D/conf2 -Ltest2"
. ./regress-common.inc

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS

# What is in the real state directories of test sockets (keys that end in _test, _test2 and so
# on) before the test: it must be the same after it. Other keys can belong to a live server.
REAL="${HOME:-/nonexistent}/.local/state/retmux"
before=$(ls -laR "$REAL"/*_test* 2>&1)

printf 'set -g @persist on\n' >"$D/conf"
printf 'set -g @persist on\n' >"$D/conf2"
cat >"$D/idle" <<'EOF2'
#!/bin/sh
exec /bin/sleep 600
EOF2
cat >"$D/marker" <<'EOF2'
#!/bin/sh
printf 'persist-marker-1\n'
exec /bin/sleep 600
EOF2
chmod 755 "$D/idle" "$D/marker" || exit 1

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX
	stop_server $TMUX2
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/idle" "$D/marker" "$D/before.json" "$D"/tmux-*.log "$D/conf" "$D/conf2"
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
stop_server $TMUX2

# (a) A stop writes nothing: state.json is the file that the last save made.
$TMUX new -d -x80 -y24 -s keep "$D/idle" || { cleanup; exit 1; }
SOCK=$($TMUX display -p '#{socket_path}')
SD="$D/state/retmux/$(key "$SOCK")"
S="$SD/state.json"
wait_until "no state.json with the session keep" '[ -f "$S" ] && grep -qF keep "$S"'
# The file must stay the same for a while: no save is under way.
n=0
while :; do
	cp "$S" "$D/before.json" || fail "cp failed"
	sleep 0.6
	cmp -s "$S" "$D/before.json" && break
	n=$((n + 1))
	[ $n -le 20 ] || fail "state.json does not settle"
done
pid=$($TMUX display -p '#{pid}')
$TMUX kill-server
wait_until "the server did not exit after kill-server" '! kill -0 "$pid" 2>/dev/null'
# A save that the stop would make comes after the settle time at the earliest: let it pass.
sleep 0.6
cmp -s "$S" "$D/before.json" || fail "kill-server changed state.json"
grep -qF keep "$S" || fail "state.json lost the session after kill-server"
stop_server $TMUX

# (b) The only session is closed by hand and the server exits (exit-empty): the empty state is
# written before the server exits (no wait for the settle time).
$TMUX2 new -d -x80 -y24 -s closeme "$D/idle" || fail "new closeme failed"
SD2="$D/state/retmux/$(key "$($TMUX2 display -p '#{socket_path}')")"
S2="$SD2/state.json"
wait_until "no state.json with the session closeme" '[ -f "$S2" ] && grep -qF closeme "$S2"'
pid=$($TMUX2 display -p '#{pid}')
$TMUX2 kill-session -t closeme || fail "kill-session failed"
wait_until "the server did not exit after its last session closed" '! kill -0 "$pid" 2>/dev/null'
grep -qF closeme "$S2" && fail "the closed session is still in state.json when the server exits"
grep -qF '"sessions":[]' "$S2" || fail "state.json is not the empty state: $(cat "$S2")"
stop_server $TMUX2

# (b2) A SIGTERM with sessions left keeps the file (the sessions come back).
$TMUX2 new -d -x80 -y24 -s again "$D/idle" || fail "new again failed"
wait_until "no state.json with the session again" 'grep -qF again "$S2"'
cp "$S2" "$D/before.json"
pid=$($TMUX2 display -p '#{pid}')
kill -TERM "$pid" || fail "kill -TERM failed"
wait_until "the server did not exit after SIGTERM" '! kill -0 "$pid" 2>/dev/null'
sleep 0.6
grep -qF again "$S2" || fail "SIGTERM emptied state.json"
stop_server $TMUX2

# (b3) A server that never had a session and exits (start-server with exit-empty on) did not
# close a last session: the saved state stays. The saved session has no window, so the restore
# makes no session (a session with windows would be restored, and the server would stay).
printf '{"version":1,"sessions":[{"name":"again","windows":[]}]}' >"$S2" || fail "write failed"
$TMUX2 start-server
stop_server $TMUX2
sleep 0.6
grep -qF again "$S2" || fail "a server that had no session emptied state.json"

# (c) exit-empty off: the server stays, and the normal save writes the empty state.
printf 'set -g @persist on\nset -g exit-empty off\n' >"$D/conf2"
$TMUX2 new -d -x80 -y24 -s gone "$D/idle" || fail "new gone failed"
wait_until "no state.json with the session gone" 'grep -qF gone "$S2"'
$TMUX2 kill-session -t gone || fail "kill-session gone failed"
wait_until "the empty state is not written with exit-empty off" 'grep -qF "\"sessions\":[]" "$S2"'
$TMUX2 show -gv exit-empty >/dev/null || fail "the server with exit-empty off is gone"
stop_server $TMUX2

# (d) Backups. A backup is made at each save (the interval is 50 ms, a save comes every 200 ms at
# most), the newest 24 stay, and a backup has no text key although state.json has one.
printf 'set -g @persist on\n' >"$D/conf"
env RETMUX_TEST_PERSIST_BACKUP_MS=50 $TMUX new -d -x80 -y24 -s bk "$D/marker" || fail "new bk failed"
SD="$D/state/retmux/$(key "$($TMUX display -p '#{socket_path}')")"
S="$SD/state.json"
B="$SD/snapshots"
wait_until "no text in state.json" 'grep -qF "\"text\"" "$S"'
i=1
while [ $i -le 30 ]; do
	$TMUX renamew -t bk: "bk$i" || fail "renamew bk$i failed"
	wait_until "bk$i is not in state.json" 'grep -qF "\"bk$i\"" "$S"'
	i=$((i + 1))
done
# The last save has made its backup and removed the oldest one.
wait_until "the backups are not 24" '[ "$(ls "$B" 2>/dev/null | wc -l)" -eq 24 ]'
wait_until "the newest backup does not have bk30" 'grep -lqF "\"bk30\"" "$B"/state-*.json'
sleep 0.6
[ "$(ls "$B" 2>/dev/null | wc -l)" -eq 24 ] || fail "the backups are not 24 after a while: $(ls "$B" 2>/dev/null | wc -l)"
for f in "$B"/*; do
	case "$f" in
	"$B"/state-[0-9]*.json) ;;
	*) fail "a file in snapshots/ is not a backup: $f" ;;
	esac
done
grep -qF '"text"' "$B"/state-*.json && fail "a backup has screen text"
grep -lqF '"bk1"' "$B"/state-*.json && fail "the oldest backup (bk1) was not removed"
[ ! -e "$B/text" ] || fail "a backup has a copy of the text files"
if [ "$(uname)" = Linux ]; then
	[ "$(stat -c %a "$B")" = 700 ] || fail "mode of snapshots/ is $(stat -c %a "$B")"
	for f in "$B"/*; do
		[ "$(stat -c %a "$f")" = 600 ] || fail "mode of $f is $(stat -c %a "$f")"
	done
fi
grep -qF '"text"' "$S" || fail "state.json has no text any more"

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
