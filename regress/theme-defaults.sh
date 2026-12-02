#!/bin/sh

# The default dark and light colours of the theme colours on a terminal with
# 256 or more colours (and the ANSI colour on other terminals).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check option colour-for-256 colour-for-the-others
check() {
	out=$($TMUX show -sv "$1")
	want="#{?#{e|>=:#{client_colours},256},$2,$3}"
	[ "$out" = "$want" ] || fail "$1: '$out', not '$want'"
}

$TMUX new -d -x40 -y10 cat || exit 1

# dark-theme-green is yellowgreen in tmux 3.8 (73fd01c986, after darkseagreen
# of 569e9d932f), so it is not checked here.

check dark-theme-black gray5 black
check dark-theme-white gray90 white
check dark-theme-light-grey gray70 white
check dark-theme-dark-grey gray15 black
check dark-theme-yellow darkgoldenrod yellow
check dark-theme-red indianred red
check dark-theme-blue skyblue3 blue
check dark-theme-cyan cadetblue cyan
check dark-theme-magenta mediumpurple magenta
check light-theme-black gray10 black
check light-theme-white gray95 white
check light-theme-light-grey gray80 white
check light-theme-dark-grey gray45 black
check light-theme-green seagreen green
check light-theme-yellow darkgoldenrod yellow
check light-theme-red indianred4 red
check light-theme-blue steelblue blue
check light-theme-cyan darkcyan cyan
check light-theme-magenta purple4 magenta

$TMUX kill-server 2>/dev/null
exit 0
