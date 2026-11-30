#!/bin/sh

# The default configuration files are not resolved with realpath: a symbolic
# link keeps its own path in config_files, and a file that does not exist is
# still listed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15
echo 'set -g @linked yes' >"$D/real.conf"
ln -s "$D/real.conf" "$D/.tmux.conf" || exit 1

HOME=$D $TMUX new -d || exit 1
files=$($TMUX display -p '#{config_files}')
case ",$files," in
*",$D/.tmux.conf,"*) ;;
*) echo "files: $files"; exit 1 ;;
esac
# The link was read.
[ "$($TMUX show -gv @linked)" = yes ] || { echo "link not read"; exit 1; }

exit 0
