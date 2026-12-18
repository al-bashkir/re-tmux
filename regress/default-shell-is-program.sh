#!/bin/sh

# A SHELL whose name is the name of the program itself is not used, as in tmux 3.8: the program
# would start itself in every pane. The name of the program is argv[0] after the last "/" (a "-" in
# front of it is dropped). default-shell is then the shell of the password entry or /bin/sh. The
# test runs the program through symlinks, as "tmux", "./tmux", "/dir/tmux", with a name that has
# the byte \351 and as the login form "-tmux", and it checks that a SHELL with another name is used.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
BIN="$DIR/bin"
REAL=$(readlink -f "$TEST_TMUX")

cleanup()
{
	cd /
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

bad=$(printf '\351')
mkdir "$BIN" || exit 1
for name in tmux "t${bad}x" -tmux other xtmux; do
	ln -s "$REAL" "$BIN/$name" || fail "ln $name failed"
done
# A client that stops on a panic leaves a file in the directory where it runs.
cd "$BIN" || exit 1

# check EXPECT SHELL COMMAND...: start a server with COMMAND and SHELL, and read default-shell.
# EXPECT is "used" (default-shell is SHELL) or "refused" (it is another path that can be run).
check()
{
	expect=$1
	shell=$2
	shift 2
	stop_server "$@" -Ltest
	SHELL="$shell" "$@" -Ltest -f/dev/null new-session -d -s t 'sleep 100' ||
		fail "$*, SHELL=$shell: new-session failed"
	got=$("$@" -Ltest show-options -gv default-shell)
	stop_server "$@" -Ltest
	case "$expect" in
	used)
		[ "$got" = "$shell" ] || fail "$*, SHELL=$shell: default-shell is '$got'"
		;;
	refused)
		case "$got" in
		"$shell") fail "$*, SHELL=$shell: the program is its own shell" ;;
		/*) ;;
		*) fail "$*, SHELL=$shell: default-shell is '$got'" ;;
		esac
		[ -x "$got" ] || fail "$*, SHELL=$shell: default-shell '$got' cannot be run"
		;;
	esac
}

check refused "$BIN/tmux" "$BIN/tmux"
check refused "$BIN/tmux" ./tmux
check refused "$BIN/tmux" env "PATH=$BIN:$PATH" tmux
check refused "$BIN/t${bad}x" "$BIN/t${bad}x"
check refused "$BIN/tmux" "$BIN/-tmux"
check used "$BIN/other" "$BIN/tmux"
check used "$BIN/xtmux" "$BIN/tmux"
check used "$BIN/tmux" "$BIN/other"
exit 0
