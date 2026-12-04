#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 does not read retmux.conf.
# Without -f, retmux reads ~/.retmux.conf, $XDG_CONFIG_HOME/retmux/retmux.conf
# and ~/.config/retmux/retmux.conf after the tmux configuration files, so a
# setting there wins. #{config_files} lists only the tmux files, as in tmux
# 3.8. With -f, retmux reads only the files that -f gives.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
. ./regress-common.inc

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
mkdir -p "$D/.config/retmux" "$D/xdg/retmux" || exit 1
printf 'set -g @order tmux\nset -g @tmux yes\n' >"$D/.tmux.conf"
echo 'set -g @order retmux' >"$D/.config/retmux/retmux.conf"
echo 'set -g @home yes' >"$D/.retmux.conf"
echo 'set -g @xdg yes' >"$D/xdg/retmux/retmux.conf"

# check OPTION VALUE: the global value of the user option (empty if unset).
check()
{
	v=$($TMUX show -gv "$1" 2>/dev/null)
	[ "$v" = "$2" ] || { echo "$1 is '$v', not '$2'"; exit 1; }
}

HOME=$D XDG_CONFIG_HOME=$D/xdg $TMUX new -d || exit 1
check @tmux yes
check @order retmux
check @home yes
check @xdg yes
files=$($TMUX display -p '#{config_files}')
case "$files" in
*retmux.conf*) echo "config_files has retmux.conf: $files"; exit 1 ;;
esac
stop_server $TMUX || exit 1

HOME=$D XDG_CONFIG_HOME=$D/xdg $TMUX -f "$D/.tmux.conf" new -d || exit 1
check @order tmux
check @home ''
check @xdg ''

exit 0
