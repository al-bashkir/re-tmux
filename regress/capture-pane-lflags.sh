#!/bin/sh

# capture-pane -L puts the line number (negative for the history) before each
# line, -F the flags of the line (H hyperlink, W wrapped, X extended, - none),
# and -H gives the hyperlinks of the lines instead of the text, once each.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# check NAME WANT FLAGS...: the captured text is WANT (a printf format).
check() {
	name=$1 want=$(printf -- "$2")
	shift 2
	got=$($TMUX capture-pane -p "$@" -S -3 -E 4 && echo x)
	got=${got%x}
	want="$want
"
	[ "$got" = "$want" ] || { printf 'got:\n%s\nwant:\n%s\n' "$got" "$want"; fail "$name"; }
}

$TMUX new -d -x20 -y5 "printf 'a\nb\n\033]8;id=1;https://x.test/1\033\\\\link1\033]8;;\033\\\\ and \033]8;;https://x.test/2\033\\\\link2\033]8;;\033\\\\\nlong long long long long long long\n\346\227\245\346\234\254\nl6\nl7\n'; sleep 100" || exit 1
sleep 1

check "-L" '-3 b\n-2 link1 and link2\n-1 long long long long\n0 long long long\n1 \346\227\245\346\234\254\n2 l6\n3 l7\n4 ' -L
check "-F" '- b\nHX link1 and link2\nW long long long long\n- long long long\nX \346\227\245\346\234\254\n- l6\n- l7\n- ' -F
check "-LF" '-3 - b\n-2 HX link1 and link2\n-1 W long long long long\n0 - long long long\n1 X \346\227\245\346\234\254\n2 - l6\n3 - l7\n4 - ' -LF
check "-H" 'https://x.test/1 https://x.test/2' -H
check "-HLF" '-2 HX https://x.test/1 https://x.test/2' -HLF

# Without a hyperlink in the lines there is nothing.
got=$($TMUX capture-pane -p -H -S -3 -E -3 && echo x)
[ "$got" = "$(printf '\nx')" ] || fail "-H without a link: '$got'"

$TMUX kill-server 2>/dev/null
exit 0
