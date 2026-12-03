#!/bin/sh

# The theme colours themeblack, themewhite, themelightgrey, themedarkgrey,
# themegreen, themeyellow, themered, themeblue, themecyan and thememagenta are
# colours of a style. The client draws each one with the colour of the server
# option dark-theme-<name> or light-theme-<name> (the theme comes from the
# server option "theme"), or with an ANSI colour for "theme terminal". The
# default colours are the ANSI colours on a terminal with less than 256
# colours. The clients run on a pty from socat, which gives no reply to the
# queries of the client, and write what they draw to a file.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }
# What a client with the given TERM and command line flags draws into $DIR/$1.
client() {
	(sleep 4 | socat - "EXEC:env TERM=$2 $TEST_TMUX -f/dev/null -Ltest $3 attach,pty,setsid,ctty,rawer" >"$DIR/$1" 2>&1 &)
	sleep 1
}
# The escape sequences of $DIR/$1 with the escape character shown as @.
seq_of() { tr '\033' '@' <"$DIR/$1"; }
has() { seq_of "$1" | grep -q "$2"; }

command -v socat >/dev/null || { echo "socat is needed"; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status-interval 1 || exit 1

# The colour names are valid in styles and the options exist.
[ "$($TMUX show -sv theme)" = detect ] || fail "theme default: '$($TMUX show -sv theme)'"
out=$($TMUX set -s theme foo 2>&1)
[ "$out" = "unknown value: foo" ] || fail "theme foo: '$out'"
for n in black white light-grey dark-grey green yellow red blue cyan magenta; do
	for t in dark light; do
		$TMUX show -sv $t-theme-$n >/dev/null || fail "no option $t-theme-$n"
	done
done
for n in black white lightgrey darkgrey green yellow red blue cyan magenta; do
	$TMUX set -g status-style "bg=theme$n" || fail "bg=theme$n"
	out=$($TMUX show -gv status-style)
	[ "$out" = "bg=theme$n" ] || fail "status-style theme$n: '$out'"
done
out=$($TMUX set -g status-style 'bg=themepink' 2>&1)
[ "$out" = "invalid style: bg=themepink" ] || fail "themepink: '$out'"
$TMUX set -gu status-style

# A terminal with 256 colours: the options give the colours of the theme.
$TMUX set -s dark-theme-green colour100 || exit 1
$TMUX set -s dark-theme-black colour50 || exit 1
$TMUX set -s light-theme-green colour200 || exit 1
$TMUX set -s light-theme-black colour60 || exit 1
$TMUX set -s theme dark || exit 1
client dark xterm "-T 256"
has dark '48;5;100' || fail "dark bg: $(seq_of dark | tail -c 300)"
has dark '38;5;50' || fail "dark fg: $(seq_of dark | tail -c 300)"
$TMUX set -s theme light || exit 1
sleep 1
has dark '48;5;200' || fail "light bg: $(seq_of dark | tail -c 300)"
has dark '38;5;60' || fail "light fg: $(seq_of dark | tail -c 300)"
# The theme colours are ANSI colours for "terminal".
$TMUX set -s theme terminal || exit 1
sleep 1
seq_of dark | tail -c 300 | grep -q '@\[30m@\[42m\|@\[42m@\[30m\|@\[30;42m\|@\[42;30m' ||
	fail "terminal: $(seq_of dark | tail -c 300)"
$TMUX detach-client -a 2>/dev/null
$TMUX detach-client 2>/dev/null
sleep 1

# Terminals with fewer colours: the ANSI colours (green background, black
# text) with the default options.
$TMUX set -su dark-theme-green
$TMUX set -su dark-theme-black
$TMUX set -s theme detect || exit 1
for term in screen xterm-16color; do
	client "$term" $term ""
	has "$term" '@\[42m' || fail "$term green: $(seq_of "$term" | tail -c 300)"
	has "$term" '@\[30m' || fail "$term black: $(seq_of "$term" | tail -c 300)"
	if has "$term" '48;5;'; then fail "$term draws 256 colours: $(seq_of "$term" | tail -c 300)"; fi
	$TMUX detach-client -a 2>/dev/null
	$TMUX detach-client 2>/dev/null
	sleep 1
done

$TMUX kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
