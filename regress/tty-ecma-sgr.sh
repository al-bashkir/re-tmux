#!/bin/sh

# Fails on tmux 3.8 on purpose: it resets all to turn one attribute off.
#
# A terminal with the feature ecmasgr turns attributes off one by one. A full
# reset is used when the next cell would need SGR 39 and SGR 22 only.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -LtestI$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestO$$ -f/dev/null"

DIR=$(mktemp -d) || exit 1

fail()
{
	echo "$*" >&2
	od -c "$DIR/bytes" >&2
	exit 1
}

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
	rm -f "$DIR/bytes" "$DIR/go" "$DIR/app"
	rmdir "$DIR"
}
trap cleanup 0 1 15

cat >"$DIR/app" <<'EOF'
while [ ! -e "$1" ]; do sleep 0.05; done
printf '\033[1;4;32mA\033[22;24mB\033[0m\r\n'
printf '\033[1;31mC\033[0mD\r\n'
# The underscore colour goes away with the underscore.
printf '\033[4;58;5;3mU\033[24;59mV\r\n'
exec sleep 100
EOF

$INNER new-session -d -s inner -x20 -y4 "sh $DIR/app $DIR/go" || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -s terminal-features 'xterm*:ecmasgr:usstyle' || exit 1

$OUTER new-session -d -s outer -x20 -y4 \
	"env TERM=xterm-256color $INNER attach-session -t inner" || exit 1
$OUTER set-option -g status off || exit 1
sleep 1
$OUTER pipe-pane -O -t outer "cat >$DIR/bytes" || exit 1
: >"$DIR/go"
sleep 1
$OUTER pipe-pane -t outer || exit 1

out=$(od -An -v -c "$DIR/bytes" | tr -d ' \n')
case $out in
*'033[22;24mB'*) ;;
*) fail "bold and underscore are not turned off one by one" ;;
esac
case $out in
*'033[39m'*) fail "SGR 39 before D" ;;
esac
case $out in
*'U'*'033[59m'*'V'*) ;;
*) fail "the underscore colour stays" ;;
esac
exit 0
