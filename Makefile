.PHONY: build run test clippy fmt gui-test gui-test-failed github_page

PUBLIC_URL ?= /
WEB_DIST ?= target/web
WEB_INDEX ?= $(WEB_DIST)/index.html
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
	@command -v wasm-bindgen >/dev/null 2>&1 || { \
		echo "error: wasm-bindgen is not installed (try 'nix develop' or 'cargo install wasm-bindgen-cli --version 0.2.126')" >&2; \
		exit 127; \
	}
	@mkdir -p "$(dir $(WEB_INDEX))" "$(WEB_DIST)"
	cargo build --release --lib --target wasm32-unknown-unknown
	wasm-bindgen --target web --out-dir "$(WEB_DIST)" --out-name timeline --no-typescript \
		target/wasm32-unknown-unknown/release/timeline.wasm
	@public_url='$(PUBLIC_URL)'; \
	case "$$public_url" in */) ;; *) public_url="$$public_url/";; esac; \
	printf '%s\n' \
		'<!DOCTYPE html>' \
		'<html lang="en">' \
		'  <head>' \
		'    <meta charset="utf-8" />' \
		'    <meta name="viewport" content="width=device-width, initial-scale=1" />' \
		'    <title>Timeline</title>' \
		'    <style>' \
		'      html,' \
		'      body {' \
		'        margin: 0;' \
		'        width: 100%;' \
		'        height: 100%;' \
		'        overflow: hidden;' \
		'        background: #1b1b1f;' \
		'        color: #e6e6e6;' \
		'        font-family: system-ui, sans-serif;' \
		'      }' \
		'      #the_canvas_id {' \
		'        display: block;' \
		'        width: 100vw;' \
		'        height: 100vh;' \
		'        outline: none;' \
		'      }' \
		'      #status {' \
		'        position: fixed;' \
		'        inset: 0;' \
		'        display: flex;' \
		'        align-items: center;' \
		'        justify-content: center;' \
		'        padding: 1rem;' \
		'        text-align: center;' \
		'        pointer-events: none;' \
		'      }' \
		'      #status[hidden] {' \
		'        display: none;' \
		'      }' \
		'    </style>' \
		'    <script type="module">' \
		"      import init from '$${public_url}timeline.js';" \
		'      init();' \
		'    </script>' \
		'  </head>' \
		'  <body>' \
		'    <div id="status">Loading timeline…</div>' \
		'    <canvas id="the_canvas_id"></canvas>' \
		'  </body>' \
		'</html>' > "$(WEB_INDEX)"
	cargo run --bin timeline-export -- "$(DATA)" "$(WEB_DIST)/data.json"
	touch "$(WEB_DIST)/.nojekyll"
	@echo "Built static site in $(WEB_DIST)/ (public URL: $(PUBLIC_URL))"
	@echo "Serve locally with: python3 -m http.server --directory $(WEB_DIST)"
	@echo "Deploy by publishing $(WEB_DIST)/ to GitHub Pages (see ai_dev/docs/web-export.md)."
