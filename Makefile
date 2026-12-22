.PHONY: build run test clippy fmt gui-test gui-test-failed github_page

PUBLIC_URL ?= /
WEB_DIST ?= dist
DATA ?=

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

# Export a native BonsaiDB project and build the static WASM site into $(WEB_DIST).
# Usage: make github_page DATA=/path/to/project [PUBLIC_URL=/repo/]
github_page:
	@if [ -z "$(DATA)" ]; then \
		echo "Usage: make github_page DATA=<project_dir> [PUBLIC_URL=/repo/]" >&2; \
		exit 2; \
	fi
	@if [ ! -d "$(DATA)" ]; then \
		echo "error: project directory does not exist: $(DATA)" >&2; \
		exit 2; \
	fi
	@command -v trunk >/dev/null 2>&1 || { \
		echo "error: trunk is not installed (try 'nix develop' or 'cargo install trunk')" >&2; \
		exit 127; \
	}
	trunk build --release --dist "$(WEB_DIST)" --public-url "$(PUBLIC_URL)"
	cargo run --bin timeline-export -- "$(DATA)" "$(WEB_DIST)/data.json"
	touch "$(WEB_DIST)/.nojekyll"
	@echo "Built static site in $(WEB_DIST)/ (public URL: $(PUBLIC_URL))"
	@echo "Serve locally with: python3 -m http.server --directory $(WEB_DIST)"
	@echo "Deploy by publishing $(WEB_DIST)/ to GitHub Pages (see .claude/docs/web-export.md)."
