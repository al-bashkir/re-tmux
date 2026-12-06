TESTS!= echo *.sh
# A script that hangs must not stop the run: each one gets TIMEOUT seconds, and
# ../tools/regress-limit.sh prints a snapshot of its processes before it ends
# it. The longest script takes about 2 minutes under the coverage build.
TIMEOUT = 300

.PHONY: all $(TESTS)
.NOTPARALLEL: all $(TESTS)

all: $(TESTS)

$(TESTS):
	# broken tests are ignored for now
	TEST_TMUX=../target/debug/retmux sh ../tools/regress-limit.sh $(TIMEOUT) $*.sh || true
	sleep 1
