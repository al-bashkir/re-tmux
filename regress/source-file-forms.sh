#!/bin/sh

# source-file: a relative path is relative to the working directory of the
# client, a glob can match more than one file (they run in the order of the
# names), -F expands the path as a format, "-" reads the standard input of the
# client, -q hides a path that matches nothing, and -n only parses. The
# errors have the full path of the file and its line, a path that matches
# nothing is "No such file or directory" with the path as given, and a file
# that is a directory cannot be read. A file with an error does not run, but
# the other files do. #{current_file} is the path of the file.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# opt NAME: the value of a user option (empty if it is not set).
opt() { $TMUX show-options -gqv "$1"; }

mkdir "$OUT/work" || fail "mkdir failed"
cd "$OUT/work" || fail "cd failed"
D=$(pwd -P)

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# A relative path, an absolute path, and an empty file.
echo 'set -g @a 1' >a.conf
$TMUX source-file a.conf || fail "source-file a.conf failed"
want "relative" "$(opt @a)" "1"
echo 'set -g @a 2' >"$D/abs.conf"
$TMUX source-file "$D/abs.conf" || fail "source-file absolute failed"
want "absolute" "$(opt @a)" "2"
: >empty.conf
$TMUX source-file empty.conf || fail "source-file empty failed"

# A glob runs the files in the order of their names. More than one path runs
# in the order of the arguments.
echo 'set -ag @o 1' >b1.conf
echo 'set -ag @o 2' >b2.conf
$TMUX source-file 'b*.conf' || fail "source-file glob failed"
want "glob" "$(opt @o)" "12"
$TMUX set-option -gu @o
$TMUX source-file b2.conf b1.conf || fail "source-file two paths failed"
want "two paths" "$(opt @o)" "21"

# -F expands the path as a format.
echo 'set -g @F 1' >s.conf
$TMUX source-file -F '#{session_name}.conf' || fail "source-file -F failed"
want "-F" "$(opt @F)" "1"

# The standard input of the client; the line of the error has the name "-".
echo 'set -g @stdin 1' | $TMUX source-file - || fail "source-file - failed"
want "stdin" "$(opt @stdin)" "1"
want "stdin error" "$(printf 'bogus\n' | $TMUX source-file - 2>&1)" "-:1: unknown command: bogus"

# #{current_file} is the path of the file, and -v shows the commands.
echo 'display-message -p "[#{current_file}]"' >cf.conf
want "current_file" "$($TMUX source-file cf.conf)" "[$D/cf.conf]"
want "-v" "$($TMUX source-file -v cf.conf)" "$D/cf.conf:1: display-message -p \"[#{current_file}]\"
[$D/cf.conf]"

# A path that matches nothing: -q hides the error. A directory cannot be read.
want "no match" "$(err source-file 'nosuch*')" "No such file or directory: nosuch*"
want "no file" "$(err source-file nosuch)" "No such file or directory: nosuch"
$TMUX source-file -q 'nosuch*' || fail "source-file -q failed"
mkdir dir || fail "mkdir failed"
want "directory" "$(err source-file dir)" "Input/output error: $D/dir"

# A file with an error does not run at all, and -n parses only.
printf 'set -g @e 1\nbogus\n' >e.conf
want "error" "$(err source-file e.conf)" "$D/e.conf:2: unknown command: bogus"
want "not run" "$(opt @e)" ""
want "-n" "$(err source-file -n e.conf)" "$D/e.conf:2: unknown command: bogus"
echo 'set -g @n 1' >n.conf
$TMUX source-file -n n.conf || fail "source-file -n failed"
want "-n does not run" "$(opt @n)" ""

# One path that fails does not stop the others.
$TMUX set-option -gu @o
want "missing, then ok" "$(err source-file a.conf nosuch b1.conf)" "No such file or directory: nosuch"
want "others run" "$(opt @o)" "1"
want "too few" "$(err source-file)" "command source-file: too few arguments (need at least 1)"

# A source-file command inside a file runs after the commands before it.
printf 'set -g @o first\nsource-file %s/inner.conf\nset -ag @o third\n' "$D" >outer.conf
echo 'set -ag @o second' >inner.conf
$TMUX source-file outer.conf || fail "source-file outer failed"
want "nested order" "$(opt @o)" "firstsecondthird"

exit 0
