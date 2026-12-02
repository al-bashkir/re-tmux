#!/bin/sh

# customize-mode lists the hooks (Session Hooks, Window & Pane Hooks, and the
# hooks of a monitor) apart from the options, and the environment (Global
# Environment, Session Environment): the preview tells what an item is, and the
# keys set, set globally, rename the key of an array and unset them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR

TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUT="$TEST_TMUX -LtestB$$ -f/dev/null"
FORMAT='CM #{?is_option,O,#{?is_environment,E,K}} #{environment_name}=#{environment_value}'

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$OUT kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	cleanup
	exit 1
}

capture() { $OUT capture-pane -p -t out:0 2>/dev/null; }

wait_mode()
{
	want=$1
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t cm:0 '#{pane_in_mode}' 2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "pane mode state is $got, expected $want"
}

start_client()
{
	$TMUX kill-server 2>/dev/null
	$OUT kill-server 2>/dev/null
	$TMUX new-session -d -s cm -n main -x 80 -y 40 'cat' ||
		fail "new-session failed"
	$OUT new-session -d -s out -x 80 -y 40 "env TERM=xterm-256color $TMUX -u attach -t cm" ||
		fail "outer client failed"
	i=0
	while [ "$i" -lt 50 ]; do
		[ "$($TMUX list-clients -F x 2>/dev/null | grep -c x)" -eq 1 ] && break
		sleep 0.2
		i=$((i + 1))
	done
}

open_customize()
{
	$TMUX customize-mode -t cm:0 -F "$FORMAT" -f "$1" || fail "customize-mode failed"
	wait_mode 1
	sleep 0.3
}

send() { $TMUX send-keys -t cm:0 "$@" || fail "send-keys failed: $*"; }
keys() { for k in "$@"; do send "$k"; done; }

replace_prompt()
{
	send C-u
	$TMUX send-keys -t cm:0 -l "$1" || fail "send literal failed: $1"
	send Enter
	sleep 0.3
}

assert_equals()
{
	[ "$1" = "$2" ] || fail "$3: got '$1', expected '$2'"
}

assert_contains()
{
	echo "$1" | grep -F -q -- "$2" || fail "$3: missing '$2' in '$1'"
}

assert_not_contains()
{
	echo "$1" | grep -F -q -- "$2" && fail "$3: found '$2' in '$1'"
	return 0
}

# A hook that is an array: the preview of the hook and of an item, a new key,
# a new command and unset.
start_client
$TMUX set-hook -g 'after-new-session[0]' 'display-message old' ||
	fail "set hook array failed"
open_customize '#{==:#{option_name},after-new-session}'
keys j Right
screen=$(capture)
assert_not_contains "$screen" "after-new-session" "an option section has a hook"
keys j j Right j
screen=$(capture)
assert_contains "$screen" "Session Hooks" "hooks section"
assert_contains "$screen" "after-new-session" "hook listed"
assert_contains "$screen" "This is a session hook." "array hook preview"
assert_not_contains "$screen" "array option" "array hook preview"
keys Right j
screen=$(capture)
assert_contains "$screen" "Run after the new-session command completes." \
	"hook text"
assert_contains "$screen" "This is a session hook." "array item preview"
assert_contains "$screen" "Hook command: display-message old" \
	"array item command"

send a
sleep 0.3
replace_prompt "1"
hooks=$($TMUX show-hooks -g after-new-session)
assert_contains "$hooks" "after-new-session[1] display-message old" \
	"renamed hook array key"
assert_not_contains "$hooks" "after-new-session[0]" "old hook array key"

send Enter
sleep 0.3
replace_prompt "display-message new"
hooks=$($TMUX show-hooks -g after-new-session)
assert_contains "$hooks" "after-new-session[1] display-message new" \
	"set hook array value"

keys u y
sleep 0.3
hooks=$($TMUX show-hooks -g after-new-session)
assert_not_contains "$hooks" "after-new-session[1]" "unset hook array item"
send q
wait_mode 0

# A hook of a window and pane, and a monitor hook.
start_client
open_customize '#{==:#{option_name},pane-bell}'
keys j j j j Right j
screen=$(capture)
assert_contains "$screen" "Window & Pane Hooks" "window and pane hooks section"
assert_contains "$screen" "Run when a pane receives a bell." "pane hook text"
assert_contains "$screen" "This is a window and pane hook." "pane hook preview"
send q
wait_mode 0

start_client
$TMUX set-hook -g -B '@mon::#{session_name}' 'display-message mon' ||
	fail "set-hook -B failed"
open_customize '#{m:@mon*,#{option_name}}'
keys j j j Right j
screen=$(capture)
assert_contains "$screen" "This hook runs when a monitor changes." \
	"monitor hook text"
assert_contains "$screen" "This is a monitor hook." "monitor hook preview"
assert_contains "$screen" "Monitor: @mon::#{session_name}" "monitor"
assert_contains "$screen" "Hook command: display-message mon" \
	"monitor hook command"
send q
wait_mode 0

# The environment: the preview, set, set for all sessions, unset.
start_client
$TMUX set-environment -t cm CMENV sv || fail "set-environment failed"
$TMUX set-environment -g CMENV gv || fail "set-environment -g failed"
open_customize '#{==:#{environment_name},CMENV}'
keys j j j j j j Right
screen=$(capture)
assert_contains "$screen" "Global Environment" "global environment section"
assert_contains "$screen" "Session Environment" "session environment section"
keys j
screen=$(capture)
assert_contains "$screen" "CMENV: CM E CMENV=sv" "session variable line"
assert_contains "$screen" "This is a session environment variable." \
	"environment preview"
assert_contains "$screen" "Variable value: sv" "environment value"
assert_contains "$screen" "Global value: gv" "environment global value"

send Enter
sleep 0.3
replace_prompt "two"
assert_equals "$($TMUX show-environment -t cm CMENV)" "CMENV=two" \
	"set session environment"

send S
sleep 0.3
replace_prompt "global"
assert_equals "$($TMUX show-environment -g CMENV)" "CMENV=global" \
	"set global environment"
assert_equals "$($TMUX show-environment -t cm CMENV)" "CMENV=two" \
	"global set changed the session variable"

keys u y
sleep 0.3
$TMUX show-environment -t cm CMENV >/dev/null 2>&1 &&
	fail "unset session environment: variable still exists"
assert_equals "$($TMUX show-environment -g CMENV)" "CMENV=global" \
	"unset the session variable changed the global one"
send q
wait_mode 0

# A global variable, a hidden one and a removed one.
start_client
$TMUX set-environment -g CMGLOBAL gv || fail "set-environment -g failed"
$TMUX set-environment -h -t cm CMHIDDEN hv || fail "set-environment -h failed"
$TMUX set-environment -r -t cm CMREMOVED || fail "set-environment -r failed"
open_customize '#{||:#{==:#{environment_name},CMGLOBAL},#{m:CM[HR]*,#{environment_name}}}'
keys j j j j j Right j
screen=$(capture)
assert_contains "$screen" "CMGLOBAL: CM E CMGLOBAL=gv" "global variable line"
assert_contains "$screen" "This is a global environment variable." \
	"global variable preview"
assert_contains "$screen" "Variable value: gv" "global variable value"
keys j Right j
screen=$(capture)
assert_contains "$screen" "CMHIDDEN: CM E CMHIDDEN=hv" "hidden variable line"
assert_contains "$screen" "This variable is hidden." "hidden variable"
keys j
screen=$(capture)
assert_contains "$screen" "-CMREMOVED" "removed variable name"
assert_contains "$screen" "Variable is removed." "removed variable"

# The help says item for the kind of thing that is set.
$OUT send-keys -t out:0 F1
sleep 0.5
screen=$(capture)
assert_contains "$screen" "Set item value" "help text"
$OUT send-keys -t out:0 Escape
send q
wait_mode 0

exit 0
