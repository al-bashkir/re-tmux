#!/bin/sh
# Fails on tmux 3.8 on purpose: the list-keys usage has another space, and an empty size is "empty".

# The parse of the arguments of a command and the texts of its errors: an
# unknown or invalid flag, a flag with no argument, -? (the usage), the
# end of the flags (-- and a single -), a flag that is repeated (the last one
# wins), too few and too many arguments, a { } argument where a string is
# needed, numbers and percentages out of range (resize-pane, resize-window,
# split-window, display-message -d, send-keys -N, display-popup) and their
# results.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# check WANT ARGS...: run the command; WANT is the exit status, a colon and
# the output (the standard error too).
check()
{
	want=$1
	shift
	got=$($TMUX "$@" 2>&1)
	got="$?:$got"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}

$TMUX new-session -d -x 200 -y 60 -s t sleep 100 || fail "new-session failed"

# Flags.
check '1:command new-window: unknown flag -x' new-window -x
check '1:command new-window: invalid flag -_' new-window -_
check '1:command new-window: -n expects an argument' new-window -n
check '1:command new-window: -t expects an argument' new-window -t
check '1:command display-message: -F expects an argument' display-message -p -F
check '1:command rotate-window: unknown flag -x' rotate-window -x
check '1:command list-windows: -F expects an argument' list-windows -F
check '1:usage: new-window [-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]' new-window '-?'
check '1:usage: list-keys [-1aNr] [-F format] [-O order] [-P prefix-string] [-T key-table] [key]' list-keys '-?'

# The end of the flags: -- and a single - are arguments.
check '0:-x' display-message -p -- -x
check '0:-' display-message -p -
check '0:--' display-message -p -- --
check '0:-F' display-message -p -- -F
check '0:-p' display-message -p -p -- -p
check '0:x' display-message -pp -p x
check '0:x' display-message -pFx
check '0:x' display-message -p -Fx
check '1:command display-message: too many arguments (need at most 1)' display-message -p -- a b
check '1:command display-message: too many arguments (need at most 1)' display-message -p -- -- x

# A flag that is repeated: the last value counts.
check '0:b' new-window -d -t t:9 -n a -n b -P -F '#{window_name}'
$TMUX kill-window -t t:9 || fail "kill-window failed"
check '0:two' display-message -p -F one -F two
check '1:only one of -F or argument must be given' display-message -p -F one -F two '#{@x}'
check '1:only one of -F or argument must be given' display-message -p -F one two

# Too few and too many arguments.
check '1:command set-option: too few arguments (need at least 1)' set-option
check '1:command set-option: too many arguments (need at most 2)' set-option -g status-left a b
check '1:command bind-key: too few arguments (need at least 1)' bind-key
check '1:command list-windows: too many arguments (need at most 0)' list-windows -t t extra
check '1:command resize-pane: too many arguments (need at most 1)' resize-pane -t t:0.0 5 6
check '1:command confirm-before: too few arguments (need at least 1)' confirm-before
check '1:command if-shell: too few arguments (need at least 2)' if-shell true
check '1:command if-shell: too many arguments (need at most 3)' if-shell true a b c
check '1:unknown command: unknown-cmd' unknown-cmd

# Arguments in { } in a file: a string where a command list is not wanted,
# a command list where a string is wanted, and the end of the flags.
conf() {
	printf '%s\n' "$1" >"$OUT/c.conf"
	got=$($TMUX source-file "$OUT/c.conf" 2>&1)
	got=$(printf '%s' "$got" | sed "s#$OUT/c.conf#F#")
	[ "$got" = "$2" ] || fail "source-file '$1': got '$got', want '$2'"
}
conf 'display-message -p { display -p x }' 'F:1: command display-message: argument 1 must be "string"'
conf 'display-message -p -F { display -p x }' 'F:1: command display-message: -F argument must be a string'
conf 'new-window -d -n { display -p x }' 'F:1: command new-window: -n argument must be a string'
conf 'run-shell { display -p z }' 'F:1: command run-shell: argument 1 must be "string"'
conf 'run-shell -C { display -p z }' 'z'
conf 'run-shell -C -- { display -p z }' 'z'
conf 'if-shell -F 1 { display -p yes } { display -p no }' 'yes'
conf 'if-shell -F 0 { display -p yes } { display -p no }' 'no'
conf 'if-shell -F 1 { display -p yes } x' 'yes'
conf 'if-shell -F 1 { display -p yes } { display -p no } x' 'F:1: command if-shell: too many arguments (need at most 3)'
conf 'confirm-before -p ok { display -p z } x' 'F:1: command confirm-before: too many arguments (need at most 1)'
conf 'display-message -p --- x' 'F:1: command display-message: invalid flag --'
conf 'display-message -p -ax' 'F:1: command display-message: unknown flag -x'
conf 'bind-key -T' 'F:1: command bind-key: -T expects an argument'
conf 'bind-key -N' 'F:1: command bind-key: -N expects an argument'
conf 'bind-key y { display -p yes }'  ''
$TMUX list-keys -T prefix y | grep -q 'display-message -p yes' ||
	fail "the binding of { display -p yes } is missing"

# Numbers.
check '1:delay invalid' display-message -d x -p x
check '1:delay invalid' display-message -d 12x -p x
check '1:delay invalid' display-message -d '' -p x
check '1:delay too small' display-message -d -1 -p x
check '1:delay too large' display-message -d 4294967296 -p x
check '1:delay too large' display-message -d 99999999999 -p x
check '0:x' display-message -d 4294967295 -p x
check '0:x' display-message -d 0 -p x
check '1:repeat count too small' send-keys -t t:0.0 -N 0 x
check '1:repeat count invalid' send-keys -t t:0.0 -N abc x
check '1:repeat count too large' send-keys -t t:0.0 -N 99999999999 x
check '1:width too small' resize-window -t t:0 -x 0
check '1:width too large' resize-window -t t:0 -x 100000
check '1:width too large' resize-window -t t:0 -x 99999999
check '1:height invalid' resize-window -t t:0 -x 10 -y abc
check '1:adjustment invalid' resize-pane -t t:0.0 -U x
check '1:adjustment too large' resize-pane -t t:0.0 -D 99999999999

# sizes TARGET1 TARGET2: the sizes of two panes.
sizes()
{
	a=$($TMUX display-message -p -t "$1" '#{pane_width}x#{pane_height}')
	b=$($TMUX display-message -p -t "$2" '#{pane_width}x#{pane_height}')
	echo "$a $b"
}

# check_resize WANT TARGET ARGS...: the status and output of resize-pane for
# the first pane of the window, then the sizes of the two panes, and then the
# layout is set again.
check_resize()
{
	want=$1
	w=$2
	shift 2
	got=$($TMUX resize-pane -t $w.0 "$@" 2>&1)
	got="$?:$got:$(sizes $w.0 $w.1)"
	[ "$got" = "$want" ] || fail "resize-pane $*: got '$got', want '$want'"
	$TMUX select-layout -t $w "$LAYOUT" || fail "select-layout failed"
}

# Widths: the windows are 200 by 60, and the percentage is of the window.
$TMUX new-window -d -t t:1 -n w1 sleep 100 || fail "new-window failed"
$TMUX split-window -d -h -t t:1 sleep 100 || fail "split-window failed"
LAYOUT=even-horizontal
$TMUX select-layout -t t:1 $LAYOUT || fail "select-layout failed"
check_resize '0::100x60 99x60' t:1 -x 50%
check_resize '0::60x60 139x60' t:1 -x 30%
check_resize '0::198x60 1x60' t:1 -x 101%
check_resize '0::1x60 198x60' t:1 -x 0%
check_resize '0::1x60 198x60' t:1 -x 0
check_resize '0::20x60 179x60' t:1 -x 20
check_resize '0::40x60 159x60' t:1 -x 20 -x 40
check_resize '0::80x60 119x60' t:1 -x 20% -x 40%
check_resize '0::40x60 159x60' t:1 -x 20% -x 40
check_resize '1:width too small:100x60 99x60' t:1 -x -1%
check_resize '1:width invalid:100x60 99x60' t:1 -x %
check_resize '1:width invalid:100x60 99x60' t:1 -x 5%x
check_resize '1:width invalid:100x60 99x60' t:1 -x 100%%
check_resize '1:width invalid:100x60 99x60' t:1 -x abc
check_resize '1:width empty:100x60 99x60' t:1 -x ''
check_resize '1:width too large:100x60 99x60' t:1 -x 99999999999

# Heights.
$TMUX new-window -d -t t:2 -n w2 sleep 100 || fail "new-window failed"
$TMUX split-window -d -t t:2 sleep 100 || fail "split-window failed"
LAYOUT=even-vertical
$TMUX select-layout -t t:2 $LAYOUT || fail "select-layout failed"
check_resize '0::200x30 200x29' t:2 -y 50%
check_resize '0::200x10 200x49' t:2 -y 10
check_resize '0::200x58 200x1' t:2 -y 101%
check_resize '0::200x20 200x39' t:2 -y 10 -y 20
check_resize '1:height invalid:200x30 200x29' t:2 -y x%
check_resize '0::200x25 200x34' t:2 -U 5
check_resize '0::200x35 200x24' t:2 -D 5
check_resize '0::200x23 200x36' t:2 -U 5 -U 7
check_resize '0::200x30 200x29' t:2 -D 0
check_resize '0::200x29 200x30' t:2 -D -1

# check_split WANT ARGS...: split-window of the first pane of a window with
# one pane, in a new pane of which the output of -P is the id, and then the
# sizes of the old pane and the new pane (the new pane is closed).
$TMUX new-window -d -t t:3 -n w3 sleep 100 || fail "new-window failed"
check_split()
{
	want=$1
	shift
	id=$($TMUX split-window -d -P -F '#{pane_id}' -t t:3.0 "$@" 2>&1)
	rc=$?
	case $id in
	%*)
		got="$rc::$(sizes t:3.0 "$id")"
		$TMUX kill-pane -t "$id" || fail "kill-pane failed"
		;;
	*) got="$rc:$id:" ;;
	esac
	[ "$got" = "$want" ] || fail "split-window $*: got '$got', want '$want'"
}
check_split '0::200x41 200x18' -l 30%
check_split '0::200x29 200x30' -l 30
check_split '0::200x29 200x30' -l 50%
check_split '0::139x60 60x60' -h -l 30%
check_split '0::169x60 30x60' -h -l 30
check_split '0::200x58 200x1' -l 0%
check_split '0::200x58 200x1' -l 0
check_split '0::200x1 200x58' -l 100%
check_split '0::200x1 200x58' -l 101%
check_split '0::200x41 200x18' -p 30
check_split '0::200x41 200x18' -l 30% -p 30
check_split '0::200x19 200x40' -l 20 -l 40
check_split '0::200x35 200x24' -l 20% -l 40%
check_split '1:invalid tiled geometry too small:' -l -5
check_split '1:invalid tiled geometry invalid:' -l x
check_split '1:invalid tiled geometry invalid:' -l 5x
check_split '1:invalid tiled geometry empty:' -l ''
check_split '1:invalid tiled geometry invalid:' -p x
check_split '1:invalid tiled geometry too large:' -p 130
check_split '1:invalid tiled geometry too large:' -l 99999999999
check_split '1:invalid tiled geometry too large:' -h -l 99999999999

# Percentages of a popup and the arguments of a menu need a client: attach one
# in a pane of a second server.
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t t:0" ||
	fail "new-session of the outer server failed"
n=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done
check '1:width invalid' display-popup -w abc -E true
check '1:width empty' display-popup -w '' -E true
check '1:width too large' display-popup -w 99999999999 -E true
check '1:height too small' display-popup -h 0 -E true
check '1:height too small' display-popup -h 0% -E true
check '1:height too small' display-popup -h -5 -E true
check '1:not enough arguments' display-menu -x 5 -y 5 a
check '1:not enough arguments' display-menu -T title a b
check '1:not enough arguments' display-menu -T title name k
check '1:command display-menu: too few arguments (need at least 1)' display-menu -x 5 -y 5

exit 0
