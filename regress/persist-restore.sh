#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# With @persist on, a server that starts again builds the saved sessions, windows and panes before
# the first command of its first client runs. Checks (all after kill-server and a new server on the
# same socket): the session names (a quote, a # and a $ in them), the window names, indexes,
# layouts (#{window_layout} is the saved string), zoom, active and last window, active pane, the
# directory of each pane, the screen text with its colours, a directory that is gone (the nearest
# parent that exists, and a line that says so), a program of the list typed again (`vim`, and
# `nvim` with -S Session.vim), an agent in its conversation by the command of
# @persist-claude-command, a session whose name exists already (skipped), a state.json that does
# not decode (moved to state.json.bad, the server starts, the first command runs) and a saved
# layout that does not fit its panes (the window is tiled, no crash).
# Safety: every program in a pane is a script of this test (or a copy of sleep), run by its
# absolute path, and the agent has @persist-claude-command with the absolute path of the fake, so
# the restore never types a bare name. HOME and ZDOTDIR are in the temp directory, so no shell
# reads the rc files of the user. The test never writes under the real $HOME.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f $D/conf -Ltest"
. ./regress-common.inc

# What is in the real state directories of test sockets (keys that end in _test, _test2 and so
# on) before the test: it must be the same after it. Other keys can belong to a live server.
REAL="${HOME:-/nonexistent}/.local/state/retmux"
before=$(ls -laR "$REAL"/*_test* 2>&1)

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
HOME="$D/home"
ZDOTDIR="$D/home"
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS HOME ZDOTDIR

cat >"$D/conf" <<EOF2
set -g @persist on
set -g @persist-claude-command "$D/claude --resume {id}"
EOF2
cat >"$D/conf2" <<EOF2
set -g @persist on
set -g @persist-claude-command "$D/claude --resume {id}"
new-session -d -s notes "$D/idle"
EOF2
cat >"$D/marker" <<'EOF2'
#!/bin/sh
printf 'persist-marker-1\n'
printf '\033[31mpersist-red\033[0m\n'
exec /bin/sleep 600
EOF2
cat >"$D/idle" <<'EOF2'
#!/bin/sh
exec /bin/sleep 600
EOF2
cat >"$D/claude" <<'EOF2'
#!/bin/sh
echo "$*" >>"${0%/*}/claude.log"
# A line every 0.1 s: the name of an agent is read at an output.
while :; do
	echo ready
	/bin/sleep 0.1
done
EOF2
chmod 755 "$D/marker" "$D/idle" "$D/claude" || exit 1
cp /bin/sleep "$D/vim" || exit 1
cp /bin/sleep "$D/nvim" || exit 1
mkdir "$D/home" "$D/dir \$x" "$D/gone" "$D/nv" || exit 1
: >"$D/home/.zshrc"
: >"$D/nv/Session.vim"

key() { printf %s "$1" | sed 's,^/,,; s,[^A-Za-z0-9._-],_,g'; }

cleanup() {
	stop_server $TMUX
	for k in "$D"/state/retmux/*; do
		rm -f "$k"/text/* "$k"/snapshots/* "$k"/state.json "$k"/state.json.tmp "$k"/state.json.bad
		rmdir "$k/text" "$k/snapshots" "$k" 2>/dev/null
	done
	rmdir "$D/state/retmux" "$D/state" 2>/dev/null
	rm -f "$D/marker" "$D/idle" "$D/claude" "$D/claude.log" "$D/vim" "$D/nvim" "$D/part1.json" \
		"$D/nv/Session.vim" "$D/home/.zshrc" "$D/home/.bash_history" "$D/home/.zsh_history" "$D/home/.sh_history" "$D/conf" "$D/conf2" "$D/hand.json" "$D"/windows-*.txt "$D"/panes-*.txt \
		"$D"/tmux-*.log
	rmdir "$D/dir \$x" "$D/gone" "$D/nv" "$D/home" 2>/dev/null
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

# The first server: two sessions, built in the order that the restore builds them (so that the
# pane IDs, which #{window_layout} holds, are the same after the restore).
SA="it's a #work"
(cd "$D" && $TMUX -v new -d -x100 -y30 -s "$SA" -n main "$D/marker") || { cleanup; exit 1; }
SOCK=$($TMUX display -p '#{socket_path}')
SD="$D/state/retmux/$(key "$SOCK")"
S="$SD/state.json"

$TMUX splitw -h -t "$SA:0" "$D/idle" || fail "splitw -h failed"
$TMUX splitw -v -t "$SA:0" "$D/idle" || fail "splitw -v failed"
$TMUX selectp -t "$SA:0.1" || fail "selectp failed"
$TMUX resizep -Z -t "$SA:0.1" || fail "resizep -Z failed"
$TMUX neww -d -t "$SA:5" -n edit "$D/idle" || fail "neww edit failed"
$TMUX selectw -t "$SA:5" || fail "selectw failed"
$TMUX new -d -s notes -n dirx -c "$D/dir \$x" "$D/marker" || fail "new notes failed"
$TMUX neww -d -t notes:1 -n gone -c "$D/gone" "$D/marker" || fail "neww gone failed"
$TMUX neww -d -t notes:2 -n agent || fail "neww agent failed"
$TMUX neww -d -t notes:3 -n nv -c "$D/nv" "exec $D/nvim 600" || fail "neww nvim failed"
$TMUX neww -d -t notes:4 -n vim "exec $D/vim 600" || fail "neww vim failed"
$TMUX neww -d -t notes:6 "$D/idle" || fail "neww auto failed"

# The agent: a fake claude (a script of this test) typed into a shell, then its session ID.
$TMUX send-keys -t notes:2 "$D/claude go" Enter || fail "send-keys failed"
wait_until "the fake claude is not an agent" '[ -n "$($TMUX display -p -t notes:2 "#{pane_agent_state}")" ]'
$TMUX set-agent-state -t notes:2 -i abc || fail "set-agent-state -i failed"

wait_until "no state.json with the names" \
	'[ -f "$S" ] && grep -qF "$SA" "$S" && grep -qF notes "$S" && grep -qF edit "$S"'
wait_until "the program vim is not in state.json" 'grep -qF "$D/vim" "$S"'
wait_until "the program nvim is not in state.json" 'grep -qF "$D/nvim" "$S"'
wait_until "the agent is not in state.json" 'grep -qF "\"abc\"" "$S"'
wait_until "the gone directory is not in state.json" 'grep -qF "$D/gone" "$S"'
wait_until "no text file with the marker" 'grep -lqF persist-marker-1 "$SD"/text/*.txt 2>/dev/null'
wait_until "no text file with the colour" 'grep -lqF persist-red "$SD"/text/*.txt 2>/dev/null'
wait_until "the last window is not in state.json" 'grep -qF "\"last\":0" "$S"'
# The panes that printed something have text: three markers and the shell of the agent.
wait_until "not every pane has text" '[ "$(grep -o "\"text\"" "$S" | wc -l)" -ge 4 ]'

# What the restored server must give again.
FW='#{session_name}|#{window_index}|#{?automatic-rename,auto,#{window_name}}|#{window_active}|#{window_last_flag}|#{window_zoomed_flag}|#{window_layout}'
FP='#{session_name}|#{window_index}|#{pane_index}|#{pane_active}|#{pane_id}'
$TMUX list-windows -a -F "$FW" >"$D/windows-before.txt" || fail "list-windows failed"
$TMUX list-panes -a -F "$FP" >"$D/panes-before.txt" || fail "list-panes failed"
[ "$(wc -l <"$D/windows-before.txt")" -eq 8 ] || fail "not 8 windows before: $(cat "$D/windows-before.txt")"
grep -qF '|1|{' "$D/windows-before.txt" || fail "no zoomed window before"

rmdir "$D/gone" || fail "rmdir gone failed"
stop_server $TMUX
cp "$S" "$D/part1.json" || fail "cp failed"

# (a) The restore: the first command is a new session that is not bare.
(cd "$D" && $TMUX -v new -d -x80 -y24 -s probe) || fail "the server does not start with a saved state"
want=$(printf "%s\nnotes\nprobe\n" "$SA")
got=$($TMUX list-sessions -F '#{session_name}')
[ "$got" = "$want" ] || fail "sessions after the restore: $got"
$TMUX list-windows -a -F "$FW" | grep -v '^probe|' >"$D/windows-after.txt"
$TMUX list-panes -a -F "$FP" | grep -v '^probe|' >"$D/panes-after.txt"
cmp -s "$D/windows-before.txt" "$D/windows-after.txt" ||
	fail "windows differ: $(diff "$D/windows-before.txt" "$D/windows-after.txt")"
cmp -s "$D/panes-before.txt" "$D/panes-after.txt" ||
	fail "panes differ: $(diff "$D/panes-before.txt" "$D/panes-after.txt")"
rm -f "$D/windows-before.txt" "$D/windows-after.txt" "$D/panes-before.txt" "$D/panes-after.txt"

path() { $TMUX display -p -t "$1" '#{pane_current_path}'; }
[ "$(path notes:0.0)" = "$D/dir \$x" ] || fail "directory of notes:0.0 is '$(path notes:0.0)'"
[ "$(path notes:3.0)" = "$D/nv" ] || fail "directory of notes:3.0 is '$(path notes:3.0)'"
[ "$(path notes:1.0)" = "$D" ] || fail "directory of the gone pane is '$(path notes:1.0)', not '$D'"

$TMUX capturep -p -t notes:0.0 | grep -q persist-marker-1 || fail "notes:0.0 has no marker text"
$TMUX capturep -p -t "$SA:0.0" | grep -q persist-marker-1 || fail "the zoomed window has no marker text"
$TMUX capturep -ep -t notes:0.0 | grep -q "$(printf '\033')\[31mpersist-red" ||
	fail "the colour of the text is gone: $($TMUX capturep -ep -t notes:0.0 | head -3 | od -c | head -5)"
$TMUX capturep -p -t notes:1.0 | grep -q "is gone" || fail "the gone pane has no 'is gone' line"
$TMUX capturep -p -t notes:1.0 | grep -qF "retmux: $D/gone" || fail "the line does not name the directory"

# The programs and the agent are typed again (at once, no wait for the prompt).
wait_until "vim is not started again" '[ "$($TMUX display -p -t notes:4.0 "#{pane_current_command}")" = vim ]'
wait_until "nvim is not typed with -S Session.vim" '$TMUX capturep -p -t notes:3.0 | grep -qF -- "-S Session.vim"'
wait_until "the agent is not resumed with the saved ID" 'grep -qF -- "--resume abc" "$D/claude.log"'
[ "$(head -1 "$D/claude.log")" = go ] || fail "claude.log starts with '$(head -1 "$D/claude.log")'"

# (b) A name that exists already is skipped, and nothing is merged.
stop_server $TMUX
cp "$D/part1.json" "$S" || fail "cp back failed"
cp "$D/conf2" "$D/conf" || fail "cp conf2 failed"
(cd "$D" && $TMUX -v new -d -s probe2) || fail "the server does not start with a name that exists"
want=$(printf "%s\nnotes\nprobe2\n" "$SA")
got=$($TMUX list-sessions -F '#{session_name}')
[ "$got" = "$want" ] || fail "sessions with a name that exists: $got"
[ "$($TMUX list-windows -t notes -F x | wc -l)" -eq 1 ] || fail "notes from the config was merged with the saved notes"
grep -q 'persist: .*notes.*exists' "$D"/tmux-server-*.log || fail "no log line about the session that exists"

# (c) A state.json that does not decode: moved to state.json.bad, the server starts, the first
# command runs, and an old .bad is replaced.
stop_server $TMUX
printf '{' >"$S" || fail "write { failed"
printf old >"$S.bad" || fail "write old failed"
printf 'set -g @persist on\nset -g @persist-claude-command "%s/claude --resume {id}"\n' "$D" >"$D/conf" || fail "conf failed"
(cd "$D" && $TMUX -v new -d -s fresh) || fail "the server does not start with a bad state.json"
[ "$($TMUX list-sessions -F '#{session_name}')" = fresh ] || fail "a bad state.json made sessions"
[ -f "$S.bad" ] || fail "no state.json.bad"
[ "$(cat "$S.bad")" = '{' ] || fail "state.json.bad is '$(cat "$S.bad")'"
grep -q 'persist: .*state.json.bad' "$D"/tmux-server-*.log || fail "no log line about state.json.bad"

# (d) A saved layout that does not fit its panes: the window is tiled, there is no crash. Three
# windows with two panes: a layout of one pane, a string that is no layout, and no layout.
stop_server $TMUX
cat >"$D/hand.json" <<'EOF2'
{"version":1,"saved":1,"last_session":"hand","sessions":[{"name":"hand","active":0,"windows":[
{"index":0,"name":"one","auto_rename":false,"layout":"{\"V\":2,\"L\":{\"t\":\"p\",\"w\":80,\"h\":24,\"x\":0,\"y\":0,\"i\":0,\"I\":\"%0\",\"a\":true}}","active_pane":0,"panes":[{"index":0,"cwd":"/"},{"index":1,"cwd":"/"}]},
{"index":1,"name":"bad","auto_rename":false,"layout":"not a layout","active_pane":1,"panes":[{"index":0,"cwd":"/"},{"index":1,"cwd":"/"}]},
{"index":2,"name":"none","auto_rename":false,"zoomed":true,"panes":[{"index":0,"cwd":"/"},{"index":1,"cwd":"/"}]}]},
{"name":"nowin","windows":[{"index":0,"name":"w","panes":[]}]}]}
EOF2
cp "$D/hand.json" "$S" || fail "cp hand.json failed"
(cd "$D" && $TMUX -v new -d -s probe3) || fail "the server does not start with a layout that does not fit"
$TMUX list-sessions -F '#{session_name}' | grep -qx hand || fail "the session hand is not restored"
# A session that has no pane is not made, and does not stay as a session with no window.
$TMUX list-sessions -F '#{session_name}' | grep -qx nowin && fail "a session with no pane was made"
for w in 0 1 2; do
	[ "$($TMUX list-panes -t hand:$w | wc -l)" -eq 2 ] || fail "hand:$w has not 2 panes"
	l=$($TMUX display -p -t hand:$w '#{window_layout}')
	case "$l" in
	*'"c":['*) ;;
	*) fail "hand:$w has no layout of two cells: $l" ;;
	esac
done
$TMUX display -p -t hand:2 '#{window_zoomed_flag}' | grep -qx 1 || fail "hand:2 is not zoomed"
grep -q 'persist: .*tiled' "$D"/tmux-server-*.log || fail "no log line about the tiled layout"
$TMUX ls >/dev/null || fail "the server does not answer"

cleanup
after=$(ls -laR "$REAL"/*_test* 2>&1)
[ "$before" = "$after" ] || { echo "the test changed $REAL"; exit 1; }
exit 0
