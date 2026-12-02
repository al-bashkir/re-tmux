#!/bin/sh

# show-options, show-window-options and show-hooks print through a format and
# take -F (tmux 7277712ca8 "Switch show-options over to using a format and add
# -F"). The format has option_name, option_value, option_value_only,
# option_is_parent, option_is_array, option_is_string, option_is_hook,
# option_is_user, option_has_value, option_array_key and option_has_array_key;
# a hook subscription also has hook_monitor_target and hook_monitor_format.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check LABEL EXPECTED COMMAND...
check() {
	label=$1
	want=$2
	shift 2
	got=$($TMUX "$@" 2>&1)
	[ "$got" = "$want" ] || fail "$label: got '$got', expected '$want'"
}

$TMUX new -d -x80 -y24 -s one 'sleep 100' || exit 1

# A number, a string and a user option.
$TMUX set -g display-time 1234 || fail "set display-time"
$TMUX set -g @words "two words" || fail "set @words"
check number '1234|0|0|0|0|1' show -gF '#{option_value}|#{option_is_string}|#{option_is_array}|#{option_is_hook}|#{option_is_user}|#{option_has_value}' display-time
check string 'status-left|1' show -gF '#{option_name}|#{option_is_string}' status-left
check user '@words|two words|1' show -gF '#{option_name}|#{option_value}|#{option_is_user}' @words

# -v makes option_value_only true and the default format print the value only;
# with -F the format decides.
check value-only '1234' show -gv display-time
check value-only-format 'x1' show -gvF 'x#{option_value_only}' display-time
check no-value-only 'x0' show -gF 'x#{option_value_only}' display-time

# The default format escapes a string and not a number.
check escaped '@words "two words"' show -g @words

# An array: one line for each key, with the key and its flag.
$TMUX set -g update-environment "AAA BBB" || fail "set update-environment"
check array-keys 'update-environment[0]=AAA:1
update-environment[1]=BBB:1' show -gF '#{option_name}[#{option_array_key}]=#{option_value}:#{option_has_array_key}' update-environment
check array-one 'AAA' show -gvF '#{option_value}' 'update-environment[0]'
check array-flag '1' show -gF '#{option_is_array}' 'update-environment[1]'

# An empty array has no value: the default format prints the name only and -v
# prints nothing, but a format given with -F is still expanded.
$TMUX set -g status-format "" || fail "set status-format"
check empty-array 'status-format' show -g status-format
check empty-array-v '' show -gv status-format
check empty-array-format 'status-format:0:0:1' show -gF '#{option_name}:#{option_has_value}:#{option_has_array_key}:#{option_is_array}' status-format
check empty-array-format-v 'status-format:0' show -gvF '#{option_name}:#{option_has_value}' status-format

# An inherited option is marked as a parent with -A; an empty array is not,
# unless it comes from the list of all options.
$TMUX set -g status-left GLOBAL || fail "set status-left"
$TMUX set -u status-left
check parent 'status-left*' show -AF '#{option_name}#{?option_is_parent,*,}' status-left
check parent-default 'status-left* GLOBAL' show -A status-left
check parent-empty-array 'status-format' show -A status-format
out=$($TMUX show -A 2>&1 | grep '^status-format')
[ "$out" = "status-format*" ] || fail "show -A all: got '$out'"
out=$($TMUX show -AF '#{option_name}:#{option_is_parent}' 2>&1 | grep '^status-left:')
[ "$out" = "status-left:1" ] || fail "show -AF all: got '$out'"

# The format applies to the list of all options too.
out=$($TMUX show -gF '#{option_name}' 2>&1 | grep -c '^display-time$')
[ "$out" = 1 ] || fail "show -gF all: display-time listed $out times"
out=$($TMUX show -gF 'X#{option_name}' 2>&1 | grep -vc '^X')
[ "$out" = 0 ] || fail "show -gF all: $out lines do not use the format"

# A window option.
$TMUX setw -g main-pane-width 40 || fail "setw main-pane-width"
check window 'main-pane-width=40' showw -gF '#{option_name}=#{option_value}' main-pane-width
check window-v '40' showw -gv main-pane-width

# A hook is a hook, and its subscription has a target and a format.
$TMUX set-hook -g window-renamed[first] "display-message renamed" || fail "set-hook"
check hook 'window-renamed[first]:1:0:display-message renamed' show-hooks -gF '#{option_name}[#{option_array_key}]:#{option_is_hook}:#{option_is_user}:#{option_value}' window-renamed
check hook-default 'window-renamed[first] display-message renamed' show-hooks -g window-renamed
$TMUX set-hook -g -B '@monitor:%*:#{pane_width}' || fail "set-hook -B"
check monitor '@monitor:%*:#{pane_width}' show-hooks -g -B @monitor
check monitor-format '@monitor|%*|#{pane_width}' show-hooks -g -BF '#{option_name}|#{hook_monitor_target}|#{hook_monitor_format}' @monitor
check monitor-flags '1:1:1:0' show-hooks -g -BF '#{option_is_hook}:#{option_is_string}:#{option_has_value}:#{option_is_array}' @monitor
out=$($TMUX show-hooks -g -B 2>&1)
[ "$out" = '@monitor:%*:#{pane_width}' ] || fail "show-hooks -B all: got '$out'"
$TMUX set-hook -g -B '@pane:%0:#{pane_width}' || fail "set-hook -B pane"
$TMUX set-hook -g -B '@win:@0:#{window_name}' || fail "set-hook -B window"
check monitor-pane '%0|#{pane_width}' show-hooks -g -BF '#{hook_monitor_target}|#{hook_monitor_format}' @pane
check monitor-window '@0|#{window_name}' show-hooks -g -BF '#{hook_monitor_target}|#{hook_monitor_format}' @win

# A user hook is listed by show-hooks but not by show unless -H is given.
$TMUX set-hook -g @user-hook "display-message user" || fail "set-hook @user-hook"
check user-hook '@user-hook "display-message user"' show-hooks -g @user-hook
out=$($TMUX show -g 2>&1 | grep -c '^@user-hook')
[ "$out" = 0 ] || fail "show -g listed the user hook"
out=$($TMUX show -gH 2>&1 | grep -c '^@user-hook')
[ "$out" = 1 ] || fail "show -gH did not list the user hook"
out=$($TMUX show -gF '#{option_name}' 2>&1 | grep -c '^@monitor$')
[ "$out" = 0 ] || fail "show -gF listed the monitor hook"
out=$($TMUX show -gHF '#{option_name}' 2>&1 | grep -c '^@monitor$')
[ "$out" = 1 ] || fail "show -gHF did not list the monitor hook"

# The usage text has the new flag.
case "$($TMUX list-commands show-options)" in
*"[-F format]"*) ;;
*) fail "show-options usage has no -F" ;;
esac
case "$($TMUX list-commands show-hooks)" in
*"[-F format]"*) ;;
*) fail "show-hooks usage has no -F" ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
