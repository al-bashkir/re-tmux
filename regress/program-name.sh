#!/bin/sh

# Run as retmux, the program calls itself retmux: the usage text and the option
# errors carry the name that the program runs as, and the socket directory
# (TMUX_TMPDIR/retmux-UID) is fixed, so retmux does not use the server of a C
# tmux on the same machine. Fails on tmux 3.8 on purpose: C tmux says tmux and
# uses the directory tmux-UID.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
trap 'TMUX_TMPDIR=$TMP $TEST_TMUX -Ltest kill-server 2>/dev/null; rm -rf "$TMP"' 0 1 15
fail() { echo "$1"; exit 1; }

# The usage text and the option errors carry the short name of argv[0]: run the
# program as retmux (see program-name-argv0.sh for other names).
ln -s "$(readlink -f "$TEST_TMUX")" "$TMP/retmux" || exit 1

case "$("$TMP/retmux" -h 2>&1)" in
"usage: retmux "*) ;;
*) fail "usage: $("$TMP/retmux" -h 2>&1 | head -n 1)" ;;
esac

case "$("$TMP/retmux" -Z 2>&1 | head -n 1)" in
"retmux: unknown option -- Z") ;;
*) fail "option error: $("$TMP/retmux" -Z 2>&1 | head -n 1)" ;;
esac

export TMUX_TMPDIR=$TMP
$TEST_TMUX -f/dev/null -Ltest new -d 'sleep 100' || exit 1
n=0
while [ ! -S "$TMP/retmux-$(id -u)/test" ]; do
	n=$((n + 1))
	[ $n -gt 50 ] && fail "no socket in $TMP/retmux-$(id -u): $(ls "$TMP")"
	sleep 0.1
done
exit 0
