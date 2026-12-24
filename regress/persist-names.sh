#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @persist.
#
# With @persist on, the names that a user sees come back after a restart. Checks: the title of a
# pane (select-pane -T, which is saved with no other change), a window that has an automatic name
# by its own automatic-rename-format (the tmux-window-name plugin names windows so), a window that
# the user named with the mark of that plugin (@tmux_window_name_enabled 0: the plugin must not
# name it again), and a window with no such options, which gets none.
# Each pane runs a script of this test (default-command), so no shell sets a title.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f $D/conf -Ltest"
. ./regress-common.inc

XDG_STATE_HOME="$D/state"
RETMUX_TEST_PERSIST_MS=200
export XDG_STATE_HOME RETMUX_TEST_PERSIST_MS

printf '#!/bin/sh\nexec /bin/sleep 600\n' >"$D/idle"
chmod 755 "$D/idle" || exit 1
printf 'set -g @persist on\nset -g default-command "%s"\n' "$D/idle" >"$D/conf"

cleanup() {
	stop_server $TMUX
	rm -f "$D"/state/retmux/*/text/* "$D"/state/retmux/*/snapshots/* "$D"/state/retmux/*/state.json
	rmdir "$D"/state/retmux/*/text "$D"/state/retmux/*/snapshots "$D"/state/retmux/* 2>/dev/null
	rmdir "$D/state/retmux" "$D/state"
	rm -f "$D/idle" "$D/conf"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 5 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1"
		sleep 0.05
	done
}
show() { $TMUX display -p -t "$1" "$2"; }

stop_server $TMUX

$TMUX new -d -x80 -y24 -s names || { cleanup; exit 1; }
$TMUX splitw -t names:0 || fail "splitw failed"
$TMUX neww -d -t names:1 || fail "neww 1 failed"
$TMUX neww -d -t names:2 || fail "neww 2 failed"
$TMUX renamew -t names:0 proj || fail "rename-window 0 failed"
$TMUX set -w -t names:0 automatic-rename-format proj || fail "set format failed"
$TMUX set -w -t names:0 automatic-rename on || fail "set automatic-rename failed"
$TMUX set -w -t names:0 @tmux_window_name_enabled 1 || fail "set mark 0 failed"
$TMUX renamew -t names:1 "it's mine" || fail "rename-window 1 failed"
$TMUX set -w -t names:1 @tmux_window_name_enabled 0 || fail "set mark 1 failed"
# A backslash in a name does not grow from one restart to the next.
$TMUX selectp -t names:1 -T 'a\b' || fail "selectp -T with a backslash"
default=$(show names:0.1 '#{pane_title}')

wait_until "the window names are not saved" 'grep -qs "it.s mine" "$D"/state/retmux/*/state.json'
S=$(echo "$D"/state/retmux/*/state.json)
$TMUX selectp -t names:0.0 -T "build #1" || fail "selectp -T failed"
wait_until "the title is not saved" 'grep -q "build #1" "$S"'

stop_server $TMUX
$TMUX new -d -s probe || fail "the server does not start again"

[ "$(show names:0.0 '#{pane_title}')" = "build #1" ] ||
	fail "the title of names:0.0 is '$(show names:0.0 '#{pane_title}')'"
[ "$(show names:1 '#{pane_title}')" = 'a\b' ] ||
	fail "the title of names:1 is '$(show names:1 '#{pane_title}')'"
[ "$(show names:0.1 '#{pane_title}')" = "$default" ] ||
	fail "the title of names:0.1 is '$(show names:0.1 '#{pane_title}')'"

# Name the automatic windows now: names:2 follows the global format, names:0 its own.
$TMUX set -g automatic-rename-format global || fail "set -g format failed"
$TMUX set -g automatic-rename on || fail "set -g automatic-rename failed"
wait_until "names:2 has no automatic name" '[ "$(show names:2 "#{window_name}")" = global ]'
[ "$(show names:0 '#{window_name}')" = proj ] ||
	fail "names:0 lost its name: '$(show names:0 '#{window_name}')'"
[ "$(show names:1 '#{window_name}')" = "it's mine" ] ||
	fail "names:1 lost its name: '$(show names:1 '#{window_name}')'"

[ "$($TMUX show -wv -t names:0 @tmux_window_name_enabled)" = 1 ] || fail "names:0 lost the mark"
[ "$($TMUX show -wv -t names:1 @tmux_window_name_enabled)" = 0 ] || fail "names:1 lost the mark"
[ -z "$($TMUX show -w -t names:2)" ] || fail "names:2 has options: $($TMUX show -w -t names:2)"

cleanup
exit 0
