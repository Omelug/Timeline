.PHONY: build run test clippy fmt gui-test gui-test-failed

build:
	cargo build

run:
	cargo run

test:
	cargo test

clippy:
	cargo clippy

fmt:
	cargo fmt

# Open the app with the test panel pre-selected (first scenario ready to run).
gui-test:
	TIMELINE_TEST_PANEL=1 cargo run

# Run scenarios headlessly, then open the app showing only the ones that failed.
# Update the awk mapping if you add new scenarios to src/app/scenarios.rs.
gui-test-failed:
	@echo "Running scenarios headlessly..."
	@idxs=$$(cargo test scenario_ 2>&1 \
		| awk '/FAILED/ && /scenario_create_event/          { print 0 } \
		       /FAILED/ && /scenario_events_and_connection/ { print 1 } \
		       /FAILED/ && /scenario_tag_creation/          { print 2 }' \
		| sort -un | paste -sd,); \
	if [ -z "$$idxs" ]; then \
		echo "All scenarios passed."; \
	else \
		echo "Failing: $$idxs — opening GUI..."; \
		TIMELINE_TEST_PANEL=1 TIMELINE_TEST_SCENARIOS="$$idxs" cargo run; \
	fi
