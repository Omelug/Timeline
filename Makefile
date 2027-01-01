.PHONY: build run test clippy fmt gui-test gui-test-failed github_page

GIT_COMMIT ?= $(shell git rev-parse --short HEAD 2>/dev/null || echo unknown)

-include .env
export

PUBLIC_URL ?= /Timeline/$(SUBDIR)/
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
# Usage: make github_page DATA=/path/to/project SUBDIR=name
#   PUBLIC_URL defaults to /Timeline/<SUBDIR>/  (matches GitHub Pages repo path)
#   SUBDIR controls the subdirectory in the gh-pages branch (required)
SUBDIR ?=
github_page:
	@if [ -z "$(DATA)" ] || [ -z "$(SUBDIR)" ]; then \
		echo "Usage: make github_page DATA=<project_dir> SUBDIR=<name>" >&2; \
		echo "  e.g. make github_page DATA=~/my-project SUBDIR=mobiles" >&2; \
		echo "  Optional: OWNER=user REPO=repo BRANCH=dev (injects gh auth token)" >&2; \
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
		"      import init from '$${public_url}timeline.js?v=$(GIT_COMMIT)';" \
		"      init('$${public_url}timeline_bg.wasm?v=$(GIT_COMMIT)');" \
		'    </script>' \
		'  </head>' \
		'  <body>' \
		'    <div id="status">Loading timeline…</div>' \
		'    <canvas id="the_canvas_id"></canvas>' \
		'  </body>' \
		'</html>' > "$(WEB_INDEX)"
	cargo run --bin timeline-export -- "$(DATA)" "$(WEB_DIST)/data.json"
	@if [ -n "$(OWNER)" ] && [ -n "$(REPO)" ]; then \
		_token=$$(gh auth token 2>/dev/null); \
		if [ -n "$$_token" ]; then \
			_branch=$${BRANCH:-main}; \
			printf '{"token":"%s","owner":"%s","repo":"%s","dev_branch":"%s","workflow_id":""}' \
				"$$_token" "$(OWNER)" "$(REPO)" "$$_branch" \
				> "$(WEB_DIST)/github_config.json"; \
			echo "GitHub config written (token from gh auth, branch: $$_branch)."; \
		else \
			echo "Warning: OWNER/REPO set but 'gh auth token' returned nothing — skipping github_config.json."; \
		fi; \
	fi
	touch "$(WEB_DIST)/.nojekyll"
	@echo "Built static site in $(WEB_DIST)/ (public URL: $(PUBLIC_URL))"
	@remote=$$(git remote get-url origin); \
	tmpdir=$$(mktemp -d); \
	if git clone --depth=1 --branch gh-pages "$$remote" "$$tmpdir" 2>/dev/null; then \
		echo "Updating existing gh-pages branch (subdir: $(SUBDIR))"; \
	else \
		git -C "$$tmpdir" init -b gh-pages && git -C "$$tmpdir" remote add origin "$$remote"; \
		echo "Creating new gh-pages branch (subdir: $(SUBDIR))"; \
	fi; \
	git -C "$$tmpdir" rm --cached -r "$(SUBDIR)" 2>/dev/null || true; \
	rm -rf "$$tmpdir/$(SUBDIR)" && mkdir -p "$$tmpdir/$(SUBDIR)"; \
	cp -r "$(WEB_DIST)/." "$$tmpdir/$(SUBDIR)/"; \
	rm -rf "$$tmpdir/$(SUBDIR)/.git"; \
	touch "$$tmpdir/.nojekyll"; \
	printf '<!DOCTYPE html>\n<html lang="en"><head><meta charset="utf-8"><title>Timeline</title>\n' \
	  '<style>body{font:16px system-ui,sans-serif;max-width:480px;margin:3rem auto;padding:0 1rem;background:#1b1b1f;color:#e6e6e6}a{color:#7eb8f7;text-decoration:none}a:hover{text-decoration:underline}ul{padding:0;list-style:none}li{margin:.5rem 0}</style>\n' \
	  '</head><body><h1>Timeline</h1><ul>\n' > "$$tmpdir/index.html"; \
	for d in "$$tmpdir"/*/; do [ -f "$$d/index.html" ] && \
	  printf '<li><a href="%s/">%s</a></li>\n' "$$(basename $$d)" "$$(basename $$d)" >> "$$tmpdir/index.html"; \
	done; \
	printf '</ul></body></html>\n' >> "$$tmpdir/index.html"; \
	git -C "$$tmpdir" add -A; \
	git -C "$$tmpdir" diff --cached --quiet \
		&& echo "Nothing changed, skipping push." \
		|| (git -C "$$tmpdir" commit -m "Deploy $(SUBDIR) $$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
		    && git -C "$$tmpdir" push -f "$$remote" gh-pages); \
	rm -rf "$$tmpdir"
