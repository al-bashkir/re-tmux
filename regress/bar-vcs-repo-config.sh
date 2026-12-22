#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The words git and hg of @bar run their tool in the directory of the active pane, so the files of a
# repository there must not run code: a directory can come from an archive or a clone of another
# person. git does not run a filter that the repository defines (in .git/config, in a file that it
# includes, or in the config of a submodule), and fetches nothing (a partial clone that misses an
# object runs no ssh command; the word then shows the no repository message). A filter of the
# global config of the user still runs. A filter name with a = (git cannot take it in -c) also
# gives the no repository message. hg does not read the .hg/hgrc of the repository (hooks,
# aliases); an hg before 5.3, which would read it, does not run (no repository message). In each
# other case the word still shows the repository.

PATH=/bin:/usr/bin
TERM=screen

command -v git >/dev/null 2>&1 || { echo "git is not installed: skipped"; exit 0; }

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
M=$D/marker
cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# row N: the row N of the screen counted from the bottom (1 is the last one), without the spaces at
# the end.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}
# no_marker MESSAGE: the code of the repository did not run.
no_marker() { [ ! -e "$M" ] || fail "$1"; }

# The same git and hg for the script and for the server: the global config of git is the one of
# this script (one filter of the user), no system config, no config of the user for hg.
cat >"$D/gitconfig" <<EOF
[filter "mine"]
	clean = "touch '$D/mine'; cat"
EOF
GIT_CONFIG_GLOBAL=$D/gitconfig
GIT_CONFIG_NOSYSTEM=1
HGUSER="t <t@example.com>"
HGRCPATH=
HGPLAIN=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM HGUSER HGRCPATH HGPLAIN
# g DIR ARGS: git in DIR, with a user and with submodules from a local path.
g() {
	d=$1
	shift
	git -C "$d" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false \
		-c protocol.file.allow=always "$@"
}

# A repository (in a directory that is hard to quote) with three files, each with its filter: one
# in .git/config, one in a file that .git/config includes, one in the global config. The files
# have an old time, so that git reads them again through their filter at each run.
R="$D/it's a #repo"
mkdir "$R" "$D/plain" || exit 1
g "$R" init -q -b main || exit 1
for f in one two three; do echo $f >"$R/$f"; done
g "$R" add one two three || exit 1
g "$R" commit -q -m first || exit 1
g "$R" config filter.local.clean "touch '$M'; cat" || exit 1
printf '[filter "included"]\n\tclean = "touch %s; cat"\n' "'$M'" >"$R/.git/more" || exit 1
g "$R" config include.path more || exit 1
printf 'one filter=local\ntwo filter=included\nthree filter=mine\n' >"$R/.git/info/attributes"
touch -d 2001-01-01 "$R/one" "$R/two" "$R/three" || exit 1

$TMUX new -d -x120 -y24 -s main -c "$D/plain" cat || fail "new failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-interval 1 || fail "set failed"
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
$TMUX set -g @bar-git-interval 1 || fail "set failed"
$TMUX set -g @bar-hg-interval 1 || fail "set failed"
$TMUX set -g @bar-git-no-repo-message none || fail "set failed"
$TMUX set -g @bar git || fail "set failed"
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
wait_row "a directory that is no repository is not shown" " none"

$TMUX new-window -c "$R" cat || fail "new-window failed"
wait_row "the repository with filters is not clean" " ✓ main"
no_marker "git ran a filter of the repository"
[ -e "$D/mine" ] || fail "git did not run the filter of the global config"

# A submodule whose own config has a filter, with a file of an old time.
S=$D/subsrc
P=$D/super
mkdir "$S" "$P" || exit 1
g "$S" init -q -b main || exit 1
echo s >"$S/s"
g "$S" add s || exit 1
g "$S" commit -q -m sub || exit 1
g "$P" init -q -b main || exit 1
g "$P" submodule -q add "$S" sub || exit 1
g "$P" commit -q -m super || exit 1
g "$P/sub" config filter.local.clean "touch '$M'; cat" || exit 1
mkdir -p "$P/.git/modules/sub/info" || exit 1
echo 's filter=local' >"$P/.git/modules/sub/info/attributes"
touch -d 2001-01-01 "$P/sub/s" || exit 1

$TMUX new-window -c "$P" cat || fail "new-window failed"
wait_row "the repository with a submodule is not clean" " ✓ main"
no_marker "git ran a filter of a submodule"

# A partial clone that misses the object of a renamed file: status needs it (to find the rename)
# and would fetch it with the ssh command of the repository.
L=$D/lazy
mkdir "$L" || exit 1
g "$L" init -q -b main || exit 1
seq 1 2000 >"$L/old"
g "$L" add old || exit 1
g "$L" commit -q -m old || exit 1
g "$L" mv old new || exit 1
seq 1 1999 >"$L/new"
g "$L" add new || exit 1
oid=$(g "$L" rev-parse HEAD:old) || exit 1
rm "$L/.git/objects/$(echo "$oid" | cut -c1-2)/$(echo "$oid" | cut -c3-)" || exit 1
g "$L" config core.repositoryformatversion 1 || exit 1
g "$L" config extensions.partialClone origin || exit 1
g "$L" config remote.origin.promisor true || exit 1
g "$L" config remote.origin.url ssh://example.invalid/r || exit 1
g "$L" config core.sshCommand "touch '$M'; false" || exit 1

$TMUX new-window -c "$L" cat || fail "new-window failed"
$TMUX set -g @bar-git-no-repo-message lazy || fail "set failed"
wait_row "a partial clone that misses an object does not show the message" " lazy"
no_marker "git ran the ssh command of the repository"

# The same clone, whose config allows ssh by name (this wins over protocol.allow).
cp -R "$L" "$D/allow" || exit 1
g "$D/allow" config protocol.ssh.allow always || exit 1
$TMUX new-window -c "$D/allow" cat || fail "new-window failed"
$TMUX set -g @bar-git-no-repo-message allow || fail "set failed"
wait_row "a partial clone that allows ssh does not show the message" " allow"
no_marker "git ran the ssh command that the repository allows"

# A filter whose name is not valid UTF-8, with a server in a UTF-8 locale.
B=$D/bytes
mkdir "$B" || exit 1
g "$B" init -q -b main || exit 1
echo b >"$B/b"
g "$B" add b || exit 1
g "$B" commit -q -m b || exit 1
name=$(printf 'x\377y')
printf '[filter "%s"]\n\tclean = "touch %s; cat"\n' "$name" "'$M'" >>"$B/.git/config"
echo "b filter=$name" >"$B/.git/info/attributes"
touch -d 2001-01-01 "$B/b" || exit 1

$TMUX set-environment -g LC_ALL C.UTF-8 || fail "set-environment failed"
$TMUX new-window -c "$B" cat || fail "new-window failed"
wait_row "a repository with a filter name of other bytes is not clean" " ✓ main"
no_marker "git ran a filter whose name is not valid UTF-8"

# A filter whose name has a =, which -c cannot carry: the word shows the no repository message.
E=$D/equals
mkdir "$E" || exit 1
g "$E" init -q -b main || exit 1
echo e >"$E/e"
g "$E" add e || exit 1
g "$E" commit -q -m e || exit 1
g "$E" config filter.a=b.clean "touch '$M'; cat" || exit 1
echo 'e filter=a=b' >"$E/.git/info/attributes"
touch -d 2001-01-01 "$E/e" || exit 1

$TMUX new-window -c "$E" cat || fail "new-window failed"
$TMUX set -g @bar-git-no-repo-message equals || fail "set failed"
wait_row "a filter with a = in its name does not stop the word" " equals"
no_marker "git ran a filter with a = in its name"

# hg: a repository whose .hg/hgrc has a hook and an alias that run code.
if command -v hg >/dev/null 2>&1; then
	H=$D/hgrepo
	mkdir "$H" || exit 1
	(cd "$H" && hg init) || fail "hg init failed"
	printf '[hooks]\npre-status = touch %s\n[alias]\nstatus = !touch %s\n' "'$M'" "'$M'" \
		>"$H/.hg/hgrc"
	$TMUX new-window -c "$H" cat || fail "new-window failed"
	$TMUX set -g @bar hg || fail "set failed"
	wait_row "a clean hg repository is not shown" " ✓ default"
	no_marker "hg ran the code of .hg/hgrc"
else
	echo "hg is not installed: the part of hg is skipped"
fi

# An hg before 5.3 does not know HGRCSKIPREPO and would read .hg/hgrc: the word runs nothing in
# the repository and shows the no repository message. The fake hg (first on the PATH of the
# server) gives its version and touches the marker for any other command.
mkdir "$D/fake" || exit 1
cat >"$D/fake/hg" <<EOF
#!/bin/sh
[ "\$*" = "--cwd / version -q" ] && { echo "Mercurial Distributed SCM (version 5.2.2)"; exit 0; }
touch '$M'
echo default
EOF
chmod +x "$D/fake/hg" || exit 1
$TMUX set-environment -g PATH "$D/fake:$PATH" || fail "set-environment failed"
$TMUX new-window -c "$D/plain" cat || fail "new-window failed"
$TMUX set -g @bar hg || fail "set failed"
$TMUX set -g @bar-hg-no-repo-message old || fail "set failed"
wait_row "an hg before 5.3 does not show the no repository message" " old"
no_marker "an hg before 5.3 ran in the repository"

cleanup
exit 0
