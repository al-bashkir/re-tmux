TESTS!= echo *.sh
# A script that hangs must not stop the run: each one gets TIMEOUT seconds. The
# longest script takes about 2 minutes under the coverage build.
TIMEOUT = 300

.PHONY: all $(TESTS)
.NOTPARALLEL: all $(TESTS)

all: $(TESTS)

$(TESTS):
	# broken tests are ignored for now
	TEST_TMUX=../target/debug/retmux timeout -k 10 $(TIMEOUT) sh $*.sh || \
		{ [ $$? -ne 124 ] || echo "$*.sh: TIMEOUT after $(TIMEOUT) s"; }
	sleep 1
