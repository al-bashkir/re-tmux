#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# With @persist on, the server writes its sessions, windows and panes to
# $XDG_STATE_HOME/retmux/KEY/state.json (and the screen text of the panes to text/N.txt) after a
# change, by itself. Checks: the names (with a quote, a # and a $), the window names, the
# directory of a pane, a program of the list, the text of a pane, the modes of the files (700 and
# 600), a pane with endless output that does not block a save, a directory that cannot be written
# (the server keeps running, the old state.json stays and parses, the next save works), the option
# @persist-text, and @persist off (nothing is written until it is turned on at run time).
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
: >"$D/conf2"
# A pane that prints a marker and waits, a pane that prints a line every 10 ms for ever, and a
# program of the list (a copy of sleep that is called vim).
cat >"$D/marker" <<'EOF2'
#!/bin/sh
printf 'persist-marker-1\n'
exec /bin/sleep 600
EOF2
cat >"$D/idle" <<'EOF2'
#!/bin/sh
exec /bin/sleep 600
EOF2
cat >"$D/spam" <<'EOF2'
#!/bin/sh
while :; do
	printf 'spam line\n'
	/bin/sleep 0.01
done
EOF2
chmod 755 "$D/marker" "$D/idle" "$D/spam" || exit 1
cp /bin/sleep "$D/vim" || exit 1
mkdir "$D/dir \$x" || exit 1

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX
	stop_server $TMUX2
	chmod 700 "$D/state/retmux/"* 2>/dev/null
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/marker" "$D/idle" "$D/spam" "$D/vim" "$D"/tmux-*.log "$D/conf" "$D/conf2"
	rmdir "$D/dir \$x" "$D"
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

# The server of -Ltest writes a log (-v), where a failed save is told.
(cd "$D" && $TMUX -v new -d -x80 -y24 -s "it's a #work" "$D/marker") || { cleanup; exit 1; }
SOCK=$($TMUX display -p '#{socket_path}')
SD="$D/state/retmux/$(key "$SOCK")"
S="$SD/state.json"

$TMUX splitw -t "it's a #work:" "$D/idle" || fail "splitw failed"
$TMUX renamew -t "it's a #work:" edit || fail "renamew failed"
$TMUX new -d -s notes "$D/idle" || fail "new notes failed"
$TMUX neww -d -t notes: -c "$D/dir \$x" "$D/idle" || fail "neww with -c failed"
$TMUX neww -d -t notes: "exec $D/vim 600" || fail "neww vim failed"

wait_until "no state.json with the names in $SD" \
	'[ -f "$S" ] && grep -qF "it'"'"'s a #work" "$S" && grep -qF notes "$S" && grep -qF edit "$S"'
grep -qF 'dir $x' "$S" || wait_until "the directory 'dir \$x' is not in state.json" 'grep -qF "dir \$x" "$S"'
wait_until "the program vim is not in state.json" 'grep -qF "$D/vim" "$S"'
grep -qF '"program"' "$S" || fail "state.json has no program"
wait_until "no text file with the marker" 'grep -lqF persist-marker-1 "$SD"/text/*.txt 2>/dev/null'

# The modes of the directory and the files (Linux stat).
if [ "$(uname)" = Linux ]; then
	[ "$(stat -c %a "$SD")" = 700 ] || fail "mode of the directory is $(stat -c %a "$SD")"
	[ "$(stat -c %a "$S")" = 600 ] || fail "mode of state.json is $(stat -c %a "$S")"
	for t in "$SD"/text/*.txt; do
		[ "$(stat -c %a "$t")" = 600 ] || fail "mode of $t is $(stat -c %a "$t")"
	done
	[ "$(stat -c %a "$SD/text")" = 700 ] || fail "mode of text/ is $(stat -c %a "$SD/text")"
fi

# A pane with endless output does not block a save of a structure change.
$TMUX neww -d -t notes: "$D/spam" || fail "neww spam failed"
$TMUX renamew -t "it's a #work:0" renamed1 || fail "renamew failed"
wait_until "renamed1 is not in state.json (endless output blocks the save)" 'grep -qF renamed1 "$S"'

# A directory that cannot be written: the server runs, the old file stays and parses (it has the
# old name), no state.json.tmp stands in for it, and a later save works.
if [ "$(id -u)" != 0 ]; then
	chmod 500 "$SD" || fail "chmod 500 failed"
	$TMUX renamew -t "it's a #work:0" renamed2 || fail "renamew failed"
	wait_until "no failed save in the log" 'grep -q "persist: save failed" "$D"/tmux-server-*.log'
	$TMUX ls >/dev/null || fail "the server does not answer after a failed save"
	grep -qF renamed1 "$S" || fail "state.json lost the old name"
	grep -qF renamed2 "$S" && fail "state.json has the new name in an unwritable directory"
	head -c1 "$S" | grep -q '{' && tail -c3 "$S" | grep -q '}' || fail "state.json does not look whole"
	[ ! -e "$S.tmp" ] || fail "state.json.tmp is left"
	chmod 700 "$SD" || fail "chmod 700 failed"
	wait_until "renamed2 is not in state.json after the directory is writable again" 'grep -qF renamed2 "$S"'
fi

# @persist-text off removes the text files at the next save, and state.json names none.
$TMUX set -g @persist-text off || fail "set @persist-text failed"
wait_until "the text files are not removed" '[ -z "$(ls "$SD/text" 2>/dev/null)" ]'
wait_until "state.json still names text" '! grep -qF "\"text\"" "$S"'

# @persist off writes nothing, and turned on at run time it starts to save.
$TMUX2 new -d -s other "$D/idle" || fail "new in the second server failed"
SD2="$D/state/retmux/$(key "$($TMUX2 display -p '#{socket_path}')")"
$TMUX2 neww -d "$D/idle" || fail "neww in the second server failed"
# There is nothing to wait for: some checks (200 ms each) must pass and write nothing.
sleep 1
[ ! -e "$SD2" ] || fail "@persist off made $SD2"
$TMUX2 set -g @persist on || fail "set @persist on failed"
wait_until "turned on at run time, no state.json is written" 'grep -qF other "$SD2/state.json" 2>/dev/null'

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
