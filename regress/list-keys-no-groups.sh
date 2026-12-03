#!/bin/sh

# list-keys prints the commands of a key binding with \; between them, also
# when they are on separate lines of a block (they were printed with \;\;,
# which cannot be read back).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP; $TMUX kill-server 2>/dev/null" 0 1 15

$TMUX new -d || exit 1
cat >$TMP <<'EOF'
bind -n F9 {
  display a
  display b
}
EOF
$TMUX source-file $TMP || exit 1

out=$($TMUX list-keys -T root F9)
case "$out" in
*'\;\;'*) echo "double separator: $out"; exit 1 ;;
*'display-message a \; display-message b') ;;
*) echo "list-keys: $out"; exit 1 ;;
esac
out=$($TMUX list-keys -Na -T root F9)
case "$out" in
*'\;\;'*) echo "double separator in notes: $out"; exit 1 ;;
*'display-message a \; display-message b') ;;
*) echo "list-keys -Na: $out"; exit 1 ;;
esac

exit 0
