#!/bin/sh

# set-hook -B name:what:format installs a subscription like refresh-client -B
# (tmux de024e04d7): the format is checked once a second and the hook, which is
# a user option, runs when its value changes. What is empty for the session,
# %* or %N for panes, @* or @N for windows. show-hooks -B lists them and set-hook
# -u -B removes one. The command of the hook is expanded with hook,
# hook_value, hook_last and the session, window and pane of the change.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# The value of an option, or an error text.
val() { $TMUX show -gv "$1" 2>&1; }
# The hooks may need up to two checks, one second apart.
wait_for() {
	i=0
	while [ $i -lt 30 ]; do
		[ "$(val "$1")" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1: '$(val "$1")', not '$2'"
}

$TMUX new -d -x80 -y24 -s one 'sleep 100' || exit 1
$TMUX splitw -d 'sleep 100' || exit 1

# A hook of the session: the first value is not a change.
$TMUX set-hook -g -B '@h_sess::#{session_name}' \
	'set -g @o_sess "#{hook}:#{hook_value}:#{hook_last}:#{hook_session_name}"' || fail "set-hook -B session"
[ "$($TMUX show-hooks -g -B @h_sess)" = '@h_sess::#{session_name}' ] || fail "show-hooks -B @h_sess: $($TMUX show-hooks -g -B @h_sess)"
[ "$($TMUX show-hooks -g -B)" = '@h_sess::#{session_name}' ] || fail "show-hooks -B: $($TMUX show-hooks -g -B)"
sleep 1.5
$TMUX rename-session two || fail "rename-session"
wait_for @o_sess '@h_sess:two:one:two'

# Panes, all of them and one: the pane that changes is in hook_pane.
$TMUX set-hook -g -B '@h_panes:%*:#{pane_title}' \
	'set -ga @o_panes "[#{hook_pane}:#{hook_value}:#{hook_last}]"' || fail "set-hook -B %*"
$TMUX set-hook -g -B '@h_pane1:%1:#{pane_title}' \
	'set -g @o_pane1 "#{hook_pane}:#{hook_value}"' || fail "set-hook -B %1"
sleep 1.5
$TMUX select-pane -t %1 -T first || fail "select-pane -T"
wait_for @o_pane1 '%1:first'
$TMUX select-pane -t %0 -T zero || fail "select-pane -T"
sleep 2.5
case "$(val @o_panes)" in
*"[%1:first:"*"[%0:zero:"*) ;;
*) fail "panes: $(val @o_panes)" ;;
esac
[ "$(val @o_pane1)" = '%1:first' ] || fail "the hook of %1 ran for another pane: $(val @o_pane1)"

# Windows: all of them, and the one of the change in hook_window.
$TMUX set-hook -g -B '@h_wins:@*:#{window_name}' \
	'set -g @o_wins "#{hook_window}:#{hook_window_index}:#{hook_window_name}:#{hook_value}"' || fail "set-hook -B @*"
$TMUX set-hook -g -B '@h_win0:@0:#{window_name}' \
	'set -g @o_win0 "#{hook_value}"' || fail "set-hook -B @0"
sleep 1.5
$TMUX rename-window -t @0 www || fail "rename-window"
wait_for @o_wins '@0:0:www:www'
wait_for @o_win0 www

# The list has every subscription, in the order of the names.
want='@h_pane1:%1:#{pane_title}
@h_panes:%*:#{pane_title}
@h_sess::#{session_name}
@h_win0:@0:#{window_name}
@h_wins:@*:#{window_name}'
[ "$($TMUX show-hooks -g -B)" = "$want" ] || fail "show-hooks -B: $($TMUX show-hooks -g -B)"

# A new subscription with the same name replaces the old one.
$TMUX set-hook -g -B '@h_sess::#{session_id}' 'set -g @o_sess x' || fail "replace"
[ "$($TMUX show-hooks -g -B @h_sess)" = '@h_sess::#{session_id}' ] || fail "replaced: $($TMUX show-hooks -g -B @h_sess)"
[ "$($TMUX show-hooks -g -B | grep -c '^@h_sess:')" = 1 ] || fail "two @h_sess"

# -a appends to the command.
$TMUX set-hook -g -B '@h_app::#{session_name}' 'display-message a' || fail "set-hook -B @h_app"
$TMUX set-hook -g -a -B '@h_app::#{session_name}' ' b' || fail "set-hook -a -B"
[ "$(val @h_app)" = 'display-message a b' ] || fail "append: $(val @h_app)"

# -u removes the subscription, the option stays.
$TMUX set-hook -g -u -B '@h_sess' || fail "set-hook -u -B"
[ -z "$($TMUX show-hooks -g -B @h_sess)" ] || fail "@h_sess is still a subscription"
[ "$($TMUX show-hooks -g -B | grep -c '^@h_sess:')" = 0 ] || fail "@h_sess is still listed"
[ "$(val @h_sess)" = 'set -g @o_sess x' ] || fail "the option was changed: $(val @h_sess)"
$TMUX rename-session three || fail "rename-session"
sleep 2.5
[ "$(val @o_sess)" = '@h_sess:two:one:two' ] || fail "the removed hook ran: $(val @o_sess)"

# An option that is removed takes its subscription with it.
$TMUX set -g -u @h_app || fail "set -u @h_app"
[ "$($TMUX show-hooks -g -B | grep -c '^@h_app:')" = 0 ] || fail "@h_app is still listed"

# Errors.
[ "$($TMUX set-hook -g -B 'foo::#{session_name}' 2>&1)" = "monitor hook name must start with @" ] ||
	fail "name: $($TMUX set-hook -g -B 'foo::#{session_name}' 2>&1)"
[ "$($TMUX set-hook -g -B 'novalue' 2>&1)" = "invalid subscription: novalue" ] ||
	fail "value: $($TMUX set-hook -g -B 'novalue' 2>&1)"
[ "$($TMUX set-hook -g -B '@x::y' a b 2>&1)" = "too many arguments" ] ||
	fail "arguments: $($TMUX set-hook -g -B '@x::y' a b 2>&1)"
[ "$($TMUX set-hook 2>&1)" = "missing argument" ] || fail "no argument: $($TMUX set-hook 2>&1)"

# A hook of a session goes with the session.
$TMUX new -d -s other 'sleep 100' || fail "new-session"
$TMUX set-hook -t other -B '@h_own::#{session_name}' 'set -g @o_own x' || fail "set-hook -B in a session"
[ "$($TMUX show-hooks -t other -B)" = '@h_own::#{session_name}' ] || fail "show-hooks -t other -B: $($TMUX show-hooks -t other -B)"
[ "$($TMUX show-hooks -g -B @h_own 2>&1)" != '@h_own::#{session_name}' ] || fail "global has @h_own"
$TMUX kill-session -t other || fail "kill-session"
sleep 2.5
[ "$($TMUX display -p ok)" = ok ] || fail "the server is gone"

$TMUX kill-server 2>/dev/null
exit 0
