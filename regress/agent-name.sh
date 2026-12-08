#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agents.
#
# The name of an agent has one rule. A name that the program gives itself (OSC 7501 app=NAME)
# wins over the guess from the process name, so a later name check does not change it back. A
# known alias shows as its main name: Claude Code reports app=claude-code, and the agent is
# "claude", the same as the guess. The fake claude is a script of this test: it prints, reports
# working with an app, prints again after a name check is due, then reports done; the @agent-done
# hook writes the name. Needs /proc (Linux).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
# claude APP DONE: the report "state=working:app=APP", then the report DONE.
cat >"$D/claude" <<'EOF'
#!/bin/sh
printf 'one\n'
sleep 1.5
printf '\033]7501;state=working:app=%s\033\\' "$1"
sleep 1.5
printf 'two\n'
sleep 0.5
printf '\033]7501;%s\033\\' "$2"
/bin/sleep 600
EOF
chmod 755 "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/claude" "$D/done"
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

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set-hook -g @agent-done "run-shell 'echo #{hook_pane} #{hook_agent_name} >>$D/done'" ||
	fail "set-hook failed"
# %1: an app name that is not the process name; %2: the alias that Claude Code reports.
$TMUX neww -d "$D/claude myagent state=done" || fail "neww failed"
$TMUX neww -d "$D/claude claude-code state=done:app=claude-code" || fail "neww failed"

wait_until "the done hooks did not run: $(cat "$D/done" 2>/dev/null)" \
	'[ -f "$D/done" ] && [ "$(wc -l <"$D/done")" -eq 2 ]'
grep -qx '%1 myagent' "$D/done" || fail "the own name did not stay: $(cat "$D/done")"
grep -qx '%2 claude' "$D/done" || fail "the alias is not the main name: $(cat "$D/done")"

cleanup
exit 0
