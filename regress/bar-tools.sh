#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The words kubernetes-context, krbtgt, network, network-ping, network-public-ip, weather, the GPU
# words (gpu-usage, gpu-ram-usage, gpu-power-draw; those of AMD read a fixture of /sys) and the
# player words (mpc, playerctl, spotify-tui, spr, mac-player) of @bar run a tool in the background
# and show its result. The tools here are fakes: scripts in a directory that is first in the PATH of
# the server (set-environment -g PATH, before @bar is set), so a kubectl, klist, ping, iw, curl, mpc
# or playerctl that is installed is never run and no network is used. network-vpn asks a fake
# tailscale when no interface of its name exists.
# Checks: the text of each word and some options; a principal, a ping server, a weather location and
# an mpc format that are hostile shell text are one literal word; a tool that never ends runs once
# only, however often the bar is drawn; a tool that fails (exit 127, as a tool that is not
# installed) shows the failed text of the word, or nothing (a missing mpc). The spr word needs the
# real jq (skipped if there is none); mac-player shows nothing off macOS.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUTER="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null"
# The servers under test (the bar), and an outer server for each: its pane runs a client of the
# server under test, so capture-pane shows what the bar draws.
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUXH="$TEST_TMUX -f/dev/null -Ltest2"
TMUXF="$TEST_TMUX -f/dev/null -Ltest3"
TMUXA="$TEST_TMUX -f/dev/null -Ltest4"
OUT="$OUTER -Ltest-o1"
OUTH="$OUTER -Ltest-o2"
OUTF="$OUTER -Ltest-o3"
OUTA="$OUTER -Ltest-o4"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
FAKE="$D/fake"
HANG="$D/hang-$$"
FAILD="$D/fail"
O=$OUT

# hang_pids: the pids of the fake tool that never ends (its script path is in the arguments).
hang_pids() { ps -eo pid,args | grep "[h]ang-$$/kubectl" | while read -r pid rest; do echo "$pid"; done; }
cleanup() {
	for pid in $(hang_pids); do kill "$pid" 2>/dev/null; done
	stop_server $OUT
	stop_server $OUTH
	stop_server $OUTF
	stop_server $OUTA
	stop_server $TMUX
	stop_server $TMUXH
	stop_server $TMUXF
	stop_server $TMUXA
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($O capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# row N: the row N of the screen of $O counted from the bottom (1 is the last one), without the
# spaces at the end.
row() { $O capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}

# fake DIR NAME BODY: a tool in DIR that runs the script BODY.
fake() {
	printf '#!/bin/sh\n%s\n' "$3" >"$1/$2" || exit 1
	chmod +x "$1/$2" || exit 1
}

# start INNER OUTER FAKEDIR: a server under test with the fake tools first in its PATH, one
# session, and an outer server with a client of it. START_ENV (NAME=VALUE words) is the
# extra environment of the server under test: it reads RETMUX_TEST_SYSROOT once, at its start.
start() {
	INNER=$1
	env $START_ENV $1 new -d -x120 -y24 -s main cat || fail "new failed"
	$1 set -s escape-time 0 || fail "set failed"
	$1 set -g status-interval 1 || fail "set failed"
	$1 set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
	$1 set-environment -g PATH "$3:/usr/bin:/bin" || fail "set-environment failed"
	$2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $1 -u attach -t main" ||
		fail "new failed"
	wait_until "the client did not attach" '[ -n "$($INNER list-clients 2>/dev/null)" ]'
}

mkdir "$FAKE" "$HANG" "$FAILD" || exit 1

# kubectl: the context, the user, the cluster and the namespace. klist: the list of caches with
# -l, else the tickets of a cache.
fake "$FAKE" kubectl "printf 'ctx\nalice\nprod\ndev\n'"
fake "$FAKE" klist 'case "$1" in
-l) printf "Principal name    Cache name\n--------------    ----------\nalice@EX.COM      KCM:1000:1\n" ;;
*) printf "Ticket cache: KCM:1000\nValid starting     Expires            Service principal\n12/05/26 09:00:00  12/05/26 19:00:00  krbtgt/EX.COM@EX.COM\n" ;;
esac'

start "$TMUX" "$OUT" "$FAKE"

# kubernetes-context.
$TMUX set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUX set -g @bar kubernetes-context || fail "set failed"
wait_row "the context is not shown" " alice@prod:dev"
$TMUX set -g @bar-kubernetes-context-hide-user on || fail "set failed"
wait_row "hide-user does not hide the user" " prod:dev"
$TMUX set -gu @bar-kubernetes-context-hide-user || fail "set failed"
$TMUX set -g @bar-kubernetes-context-show-only-context on || fail "set failed"
wait_row "show-only-context does not show the context" " ctx"
$TMUX set -g @bar-kubernetes-context-label K8s || fail "set failed"
wait_row "the label is not shown" " K8s ctx"
$TMUX set -gu @bar-kubernetes-context-show-only-context || fail "set failed"
$TMUX set -gu @bar-kubernetes-context-label || fail "set failed"
wait_row "the context is not shown again" " alice@prod:dev"

# krbtgt: no principal, no block. The principal 'alice' finds the cache of alice@EX.COM.
$TMUX set -g @bar-krbtgt-interval 1 || fail "set failed"
$TMUX set -g @bar krbtgt || fail "set failed"
wait_row "krbtgt shows a block with no principal" ""
$TMUX set -g @bar-krbtgt-principal alice || fail "set failed"
wait_row "the expiry time is not shown" " alice@ 19:00:00"
$TMUX set -g @bar-krbtgt-label KRB || fail "set failed"
wait_row "the label is not shown" " KRB alice@ 19:00:00"
$TMUX set -gu @bar-krbtgt-label || fail "set failed"
# A principal that has no cache: a dash. (Another command, so its own first result is awaited; the
# word shows the last result of the word until then.)
$TMUX set -g @bar-krbtgt-principal bob || fail "set failed"
wait_row "a principal with no cache is not shown with a dash" " bob@ -"
# A principal that is shell text is one word: it runs nothing.
$TMUX set -g @bar-krbtgt-principal "x; touch $D/pwn" || fail "set failed"
wait_row "a hostile principal is not shown" " x; touch $D/pwn@ -"
[ ! -e "$D/pwn" ] || fail "a principal ran as shell text"

# The network words. Fakes only: no word may call the real ping, iw or curl. Each fake logs its
# arguments, so a check can see what the word asked for. ping fails while $D/down exists; iw shows
# no Wi-Fi network while $D/nowifi exists; curl answers the public address for its URL, else a
# weather. (A word shows the last result of the same word until its own first result: each check
# below waits for a text that the one before does not show.)
fake "$FAKE" ping "printf '%s\n' \"\$*\" >>'$D/ping.log'
[ -e '$D/down' ] && exit 1
printf 'PING x\n--- statistics ---\nrtt min/avg/max/mdev = 11.123/12.345/13.000/0.500 ms\n'"
fake "$FAKE" iw "[ -e '$D/nowifi' ] && exit 0
printf 'phy#0\n\tInterface wlp0s20f3\n\t\tssid HomeNet\n'"
fake "$FAKE" curl "printf '%s\n' \"\$*\" >>'$D/curl.log'
for last; do :; done
if [ \"\$last\" = https://ifconfig.me ]; then printf '203.0.113.7'; else printf 'Clear:+20\302\260C:Town\n200'; fi"
# logged TEXT FILE: has the tool logged a line with TEXT?
logged() { grep -qF -- "$1" "$2" 2>/dev/null; }

$TMUX set -g @bar-network-interval 1 || fail "set failed"
$TMUX set -g @bar network || fail "set failed"
wait_row "the Wi-Fi name is not shown" " HomeNet"
touch "$D/nowifi"
wait_row "a network with no Wi-Fi is not shown as Ethernet" " Ethernet"
touch "$D/down"
wait_row "a network that is down is not shown as Offline" " Offline"
$TMUX set -g @bar-network-offline-label Down || fail "set failed"
wait_row "the offline label is not shown" " Down"
rm "$D/down" "$D/nowifi"

$TMUX set -g @bar-network-ping-interval 1 || fail "set failed"
$TMUX set -g @bar network-ping || fail "set failed"
wait_row "the ping time is not shown" " 12.345 ms"
# A server that is shell text is one word of the ping: it runs nothing, and the ping gets it whole.
$TMUX set -g @bar-network-ping-server "x; touch $D/pwned" || fail "set failed"
# Two runs of it (the interval is 1 s) have the whole text as one argument.
wait_until "the ping did not get the server twice" \
	'[ "$(grep -cF -- "-w 2 x; touch $D/pwned" "$D/ping.log")" -ge 2 ]'
[ ! -e "$D/pwned" ] || fail "a server ran as shell text"

$TMUX set -g @bar-network-public-ip-interval 1 || fail "set failed"
$TMUX set -g @bar network-public-ip || fail "set failed"
wait_row "the public address is not shown" " IP203.0.113.7"
$TMUX set -g @bar-network-public-ip-label "" || fail "set failed"
wait_row "the empty label is not used" " 203.0.113.7"

$TMUX set -g @bar-weather-interval 1 || fail "set failed"
$TMUX set -g @bar weather || fail "set failed"
wait_row "the weather is not shown" " $(printf '\342\230\200') 20$(printf '\302\260')C Town"
$TMUX set -g @bar-weather-show-location off || fail "set failed"
wait_row "show-location off does not hide the place" " $(printf '\342\230\200') 20$(printf '\302\260')C"
# A location with a quote and a space is encoded into the URL; it is not shell text.
$TMUX set -g @bar-weather-location "New York'; touch $D/pwned2" || fail "set failed"
wait_until "weather did not ask for the location" \
	'logged "wttr.in/New%20York%27%3B%20touch%20" "$D/curl.log"'
[ ! -e "$D/pwned2" ] || fail "a location ran as shell text"

# The GPU words with a fake nvidia-smi: it answers by the query in its arguments, and logs them.
fake "$FAKE" nvidia-smi "printf '%s\n' \"\$*\" >>'$D/nvidia.log'
case \"\$*\" in
*utilization.gpu*) printf '23\n' ;;
*memory.used*) printf '3072, 8192\n' ;;
*power.draw*) printf '95.37, 250.00\n' ;;
esac"
$TMUX set -g @bar-gpu-usage-interval 1 || fail "set failed"
$TMUX set -g @bar-gpu-ram-usage-interval 1 || fail "set failed"
$TMUX set -g @bar-gpu-power-draw-interval 1 || fail "set failed"
$TMUX set -g @bar gpu-usage || fail "set failed"
wait_row "the GPU use is not shown" " GPU |23%|"
$TMUX set -g @bar-gpu-usage-label "" || fail "set failed"
wait_row "the empty GPU label is not used" " |23%|"
$TMUX set -g @bar gpu-ram-usage || fail "set failed"
wait_row "the VRAM use is not shown" " VRAM |3GB/8GB|"
$TMUX set -g @bar-gpu-ram-usage-used-accuracy .1f || fail "set failed"
$TMUX set -g @bar-gpu-ram-usage-total-accuracy .1f || fail "set failed"
wait_row "the accuracy is not used" " VRAM |3.0GB/8.0GB|"
$TMUX set -g @bar-gpu-ram-usage-percent on || fail "set failed"
wait_row "the VRAM percent is not shown" " VRAM |37%|"
$TMUX set -g @bar gpu-power-draw || fail "set failed"
wait_row "the power draw is not shown" " GPU |95W/250W|"
$TMUX set -g @bar-gpu-power-draw-percent on || fail "set failed"
wait_row "the power percent is not shown" " GPU |38%|"
logged "--query-gpu=power.draw,power.limit --format=csv,noheader,nounits" "$D/nvidia.log" ||
	fail "nvidia-smi did not get the power query"

# The player words with fake players. mpc says its song with extra spaces and logs its arguments;
# playerctl says one title; spt has a device and a song; spotify_player says its state as JSON,
# which the real jq turns into two lines ($D/paused makes it `false`).
fake "$FAKE" mpc "printf '%s\n' \"\$*\" >>'$D/mpc.log'
printf 'Song  -   Artist\n'"
fake "$FAKE" playerctl "printf 'Now playing: A - B - C\n'"
fake "$FAKE" spt 'case "$1" in
list) printf "Device 1\n" ;;
*) printf "A song\n" ;;
esac'
fake "$FAKE" spotify_player "if [ -e '$D/paused' ]; then play=false; else play=true; fi
printf '{\"is_playing\":%s,\"item\":{\"name\":\"Song\",\"artists\":[{\"name\":\"Artist\"}]}}' \"\$play\""
$TMUX set -g @bar-mpc-interval 1 || fail "set failed"
$TMUX set -g @bar mpc || fail "set failed"
wait_row "the mpc song is not shown" " Song - Artist"
# A format that is shell text is one word: mpc gets it whole and nothing runs.
$TMUX set -g @bar-mpc-format "x'; touch $D/pwned3" || fail "set failed"
wait_until "mpc did not get the format whole" 'logged "current -f x'"'"'; touch $D/pwned3" "$D/mpc.log"'
[ ! -e "$D/pwned3" ] || fail "a format ran as shell text"
$TMUX set -g @bar-playerctl-interval 1 || fail "set failed"
$TMUX set -g @bar playerctl || fail "set failed"
wait_row "the playerctl title is not shown" " Now playing: A - B - C"
$TMUX set -g @bar-playerctl-length 10 || fail "set failed"
wait_row "the playerctl length is not used" " Now playin"
$TMUX set -g @bar-spotify-tui-interval 1 || fail "set failed"
$TMUX set -g @bar spotify-tui || fail "set failed"
wait_row "the spotify-tui song is not shown" " A song"
$TMUX set -g @bar-spotify-tui-max-len 3 || fail "set failed"
wait_row "the spotify-tui max-len is not used" " A s"
if command -v jq >/dev/null; then
	$TMUX set -g @bar-spr-interval 1 || fail "set failed"
	$TMUX set -g @bar spr || fail "set failed"
	wait_row "the spr song is not shown" " $(printf '\342\231\252') Artist - Song"
	touch "$D/paused"
	wait_row "the spr pause icon is not shown" " $(printf '\342\235\232\342\235\232') Artist - Song"
	$TMUX set -g @bar-spr-length 6 || fail "set failed"
	wait_row "the spr length is not used" " $(printf '\342\235\232\342\235\232') Artist..."
	$TMUX set -g @bar-spr-pause-icon "" || fail "set failed"
	wait_row "the empty spr icon is not used" " Artist..."
	rm "$D/paused"
else
	echo "bar-tools.sh: jq is not installed: the spr word is not checked"
fi
# mac-player is for macOS only: on other systems it shows nothing (and runs nothing).
if [ "$(uname)" != Darwin ]; then
	$TMUX set -g @bar "mac-player mpc" || fail "set failed"
	wait_row "mac-player shows a block off macOS" " Song - Artist"
fi

# network-vpn with Tailscale: no interface of that name, so the word asks `tailscale status` (a
# fake: the real one is never run). The node with an exit node is named; the bare word is the
# label. It shows nothing when no node is an exit node.
fake "$FAKE" tailscale "printf '100.64.0.1  node-a  alice@  linux  -\n'
[ -e '$D/noexit' ] || printf '100.64.0.2  exit-1  alice@  linux  active; exit node; direct\n'"
$TMUX set -g @bar-network-vpn-interface no-such-iface0 || fail "set failed"
$TMUX set -g @bar-network-vpn-interval 1 || fail "set failed"
$TMUX set -g @bar network-vpn || fail "set failed"
wait_row "the Tailscale exit node is not shown" " Tailscale"
$TMUX set -g @bar-network-vpn-verbose true || fail "set failed"
wait_row "the verbose Tailscale exit node is not shown" " $(printf '\363\260\214\230') exit-1"
$TMUX set -g @bar-network-vpn-label "VPN " || fail "set failed"
wait_row "the Tailscale label is not used" " VPN exit-1"
touch "$D/noexit"
wait_row "Tailscale with no exit node shows a block" ""
rm "$D/noexit"

# A tool that never ends: one process only, though the interval is 1 s and the bar is drawn
# every second. It ends once (the marker file), so no tool is left when the script ends.
fake "$HANG" kubectl "if [ -e '$HANG/seen' ]; then exit 1; fi
: >'$HANG/seen'
while :; do sleep 1; done"
start "$TMUXH" "$OUTH" "$HANG"
O=$OUTH
$TMUXH set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUXH set -g @bar kubernetes-context || fail "set failed"
wait_until "the tool that never ends did not start" '[ -n "$(hang_pids)" ]'
n=0
while [ $n -lt 4 ]; do
	sleep 1
	n=$((n + 1))
	[ "$(hang_pids | wc -l)" -le 1 ] || fail "more than one tool that never ends runs"
done
[ "$(hang_pids | wc -l)" -eq 1 ] || fail "the tool that never ends is not running"
pid=$(hang_pids)
child=$(ps -eo pid,ppid | while read -r p pp; do [ "$pp" = "$pid" ] && echo "$p"; done | head -n 1)
kill "$pid" || fail "kill failed"
if [ -n "$child" ]; then
	wait_until "the child of the tool that never ends did not end" '! kill -0 "$child" 2>/dev/null'
fi
wait_until "the tool that never ends did not end" '[ "$(hang_pids | wc -l)" -eq 0 ]'
# The next run fails at once (the marker), and the word shows its failed text.
wait_row "a tool that was killed does not show the failed text" " kubeconfig not valid"
[ "$(hang_pids | wc -l)" -eq 0 ] || fail "a second tool that never ends runs"

# A tool that fails with 127 (as a tool that is not installed): the failed text, or nothing.
fake "$FAILD" kubectl "exit 127"
start "$TMUXF" "$OUTF" "$FAILD"
O=$OUTF
$TMUXF set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUXF set -g @bar kubernetes-context || fail "set failed"
wait_row "a failed tool does not show kubeconfig not valid" " kubeconfig not valid"
$TMUXF set -g @bar-kubernetes-context-hide-no-config on || fail "set failed"
wait_row "hide-no-config does not hide the failed text" ""
# No nvidia-smi (exit 127) and NVIDIA forced: `unknown`, never the error text of the tool.
fake "$FAILD" nvidia-smi "echo 'nvidia-smi: not found'; exit 127"
$TMUXF set -g @bar-gpu-force nvidia || fail "set failed"
$TMUXF set -g @bar-gpu-usage-interval 1 || fail "set failed"
$TMUXF set -g @bar gpu-usage || fail "set failed"
wait_row "a missing nvidia-smi does not show unknown" " GPU unknown"
# A missing mpc (exit 127, with an error text): no block, never the text. It has run twice (the
# first result is stored when the second run starts), and the row is still the GPU word only.
fake "$FAILD" mpc "printf '%s\n' run >>'$D/mpc127.log'
echo 'mpc: not found'; exit 127"
$TMUXF set -g @bar-mpc-interval 1 || fail "set failed"
$TMUXF set -g @bar "mpc gpu-usage" || fail "set failed"
wait_until "the missing mpc did not run twice" '[ "$(cat "$D/mpc127.log" 2>/dev/null | grep -c run)" -ge 2 ]'
wait_row "a missing mpc shows a block" " GPU unknown"

# The cards of AMD are read from /sys by the server itself (no tool): a fixture tree under
# RETMUX_TEST_SYSROOT, one card with the power files of its hwmon, and a connector entry that is no
# card. The server reads the variable once, at its start. No nvidia-smi runs with force amd.
SYS="$D/sys-root"
CARD="$SYS/sys/class/drm/card0/device"
mkdir -p "$CARD/hwmon/hwmon0" "$SYS/sys/class/drm/card0-DP-1" || fail "mkdir failed"
printf '42\n' >"$CARD/gpu_busy_percent"
printf '1288490188\n' >"$CARD/mem_info_vram_used"
printf '8589934592\n' >"$CARD/mem_info_vram_total"
printf '45000000\n' >"$CARD/hwmon/hwmon0/power1_average"
printf '250000000\n' >"$CARD/hwmon/hwmon0/power1_cap_max"
rm -f "$D/nvidia.log"
START_ENV="RETMUX_TEST_SYSROOT=$SYS" start "$TMUXA" "$OUTA" "$FAKE"
O=$OUTA
$TMUXA set -g @bar-gpu-force amd || fail "set failed"
$TMUXA set -g @bar gpu-usage || fail "set failed"
wait_row "the AMD use is not shown" " GPU 42%"
$TMUXA set -g @bar gpu-ram-usage || fail "set failed"
wait_row "the AMD VRAM is not shown" " VRAM 1.2GB/8.0GB"
$TMUXA set -g @bar gpu-power-draw || fail "set failed"
wait_row "the AMD power is not shown" " GPU 45/250W"
# The use changes in the file: the next draw shows it (no tool, no interval).
printf '17\n' >"$CARD/gpu_busy_percent"
$TMUXA set -g @bar gpu-usage || fail "set failed"
wait_row "the AMD use is not read again" " GPU 17%"
[ ! -e "$D/nvidia.log" ] || fail "nvidia-smi ran with force amd"

cleanup
exit 0
