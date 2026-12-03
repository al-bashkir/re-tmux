# Helpers for the customize-mode scripts: a server (-LtestA) with a session
# "cm" and an outer client server (-LtestB) that shows it, 80x24.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR

TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUT="$TEST_TMUX -LtestB$$ -f/dev/null"
FORMAT='CM #{?is_option,O,#{?is_environment,E,K}} #{option_name}#{environment_name}#{key}=#{option_value}#{environment_value}'

cleanup_servers()
{
	$TMUX kill-server 2>/dev/null
	$OUT kill-server 2>/dev/null
	sleep 0.5
}

cleanup()
{
	cleanup_servers
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	cleanup
	exit 1
}

capture()
{
	$OUT capture-pane -p -t out:0 2>/dev/null
}

settle()
{
	sleep 0.3
}

wait_clients()
{
	i=0
	while [ "$i" -lt 50 ]; do
		c=$($TMUX list-clients -F x 2>/dev/null | grep -c x)
		[ "$c" -eq "$1" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "expected $1 clients, have $c"
}

wait_mode()
{
	want=$1

	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t cm:0 '#{pane_in_mode}' \
		    2>/dev/null)
		[ "$got" = "$want" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "pane mode state is $got, expected $want"
}

assert_alive()
{
	$TMUX display-message -p 'alive' >/dev/null 2>&1 ||
		fail "$1: server exited"
}

start_client()
{
	cleanup_servers
	$TMUX new-session -d -s cm -n main -x 80 -y 24 'cat' ||
		fail "new-session failed"
	$OUT new-session -d -s out -x 80 -y 24 "$TMUX attach -t cm" ||
		fail "outer client failed"
	wait_clients 1
}

open_customize()
{
	if [ "$#" -eq 0 ]; then
		$TMUX customize-mode -t cm:0 -F "$FORMAT" ||
			fail "customize-mode failed"
	else
		$TMUX customize-mode -t cm:0 -F "$FORMAT" -f "$1" ||
			fail "customize-mode failed"
	fi
	wait_mode 1
	settle
}

send()
{
	$TMUX send-keys -t cm:0 "$@" || fail "send-keys failed: $*"
}

send_literal()
{
	$TMUX send-keys -t cm:0 -l -- "$1" || fail "send literal failed: $1"
}

repeat_key()
{
	key=$1
	count=$2

	i=0
	while [ "$i" -lt "$count" ]; do
		send "$key"
		i=$((i + 1))
	done
}

replace_prompt()
{
	send C-u
	send_literal "$1"
	send Enter
	settle
}

assert_equals()
{
	got=$1
	want=$2
	what=$3

	[ "$got" = "$want" ] ||
		fail "$what: got '$got', expected '$want'"
}

assert_empty()
{
	got=$1
	what=$2

	[ -z "$got" ] || fail "$what: got '$got', expected empty"
}

assert_contains()
{
	text=$1
	needle=$2
	what=$3

	echo "$text" | grep -F -q "$needle" ||
		fail "$what: missing '$needle' in '$text'"
}

assert_not_contains()
{
	text=$1
	needle=$2
	what=$3

	echo "$text" | grep -F -q "$needle" &&
		fail "$what: found '$needle' in '$text'"
	return 0
}
