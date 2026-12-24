# Emberfield. `make help` lists the targets.
EMULATOR_HOST ?= 127.0.0.1:8686
ENTERPRISE_HOST ?= 127.0.0.1:8696
TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)

.PHONY: help check test ui editor emulator enterprise-emulator seed pipediff sample-emulator sample sample-catalogue web web-fake desktop desktop-check bundle

help:             ## list the targets
	@grep -E '^[a-z-]+: .*##' $(MAKEFILE_LIST) | sed -E 's/: .*## /\t/' | expand -t 12

check: ui         ## format, lint wall, and every test (needs both emulators: make emulator, make enterprise-emulator)
	cargo fmt --all --check
	cargo clippy --workspace --exclude ef-ui --all-targets
	cargo clippy -p ef-ui --target wasm32-unknown-unknown
	cargo check -q -p ef-query --target wasm32-unknown-unknown
	EF_EMULATOR_HOST=$(EMULATOR_HOST) EF_ENTERPRISE_HOST=$(ENTERPRISE_HOST) cargo test --workspace --exclude ef-ui

test:             ## the tests that need nothing running
	cargo test --workspace --exclude ef-ui

# The interface builds in its own target directory: trunk copies every JavaScript snippet it finds
# in the target directory into dist, and a directory shared with other projects holds theirs.
ui:               ## build the interface bundle (crates/ef-ui/dist)
	cd crates/ef-ui && CARGO_TARGET_DIR=$(CURDIR)/target/ui trunk build

editor:           ## rebuild the vendored query-editor bundle (after changing dev/editor)
	cd dev/editor && npm ci --no-audit --no-fund && npm run -s build

# The Firebase CLI is pinned in dev/emulator/package.json and installed there on first use.
FIREBASE := npx --no-install firebase
dev/emulator/node_modules: dev/emulator/package-lock.json
	cd dev/emulator && npm ci --no-audit --no-fund
	touch dev/emulator/node_modules

emulator: dev/emulator/node_modules  ## start a local Firestore emulator on $(EMULATOR_HOST)
	cd dev/emulator && $(FIREBASE) emulators:start --only firestore --project demo-emberfield

enterprise-emulator: dev/emulator/node_modules  ## a second emulator, Enterprise edition, on $(ENTERPRISE_HOST): pipelines
	cd dev/emulator && $(FIREBASE) emulators:start --only firestore --project demo-emberfield-enterprise --config firebase.enterprise.json

seed:             ## fill both emulators with the demo data
	dev/seed.sh $(EMULATOR_HOST)
	dev/seed.sh $(ENTERPRISE_HOST) demo-emberfield-enterprise

pipediff:         ## compare pipeline answers with core answers on the sample data (both emulators, a few minutes)
	cargo build -q --release -p ef-seed -p ef-gcp --example pipediff
	$(TARGET_DIR)/release/ef-seed --host $(EMULATOR_HOST) --project demo-ember-supply --scale small
	$(TARGET_DIR)/release/ef-seed --host $(ENTERPRISE_HOST) --project demo-ember-supply --scale small
	$(TARGET_DIR)/release/examples/pipediff $(EMULATOR_HOST) $(ENTERPRISE_HOST)

sample-emulator: dev/emulator/node_modules  ## start an emulator whose project is the sample company (stop the other one first)
	cd dev/emulator && $(FIREBASE) emulators:start --only firestore --project demo-ember-supply

sample:           ## write the sample database (docs/sample-data.md) into the emulator
	cargo run -q --release -p ef-seed -- --host $(EMULATOR_HOST)

sample-catalogue: ## rewrite docs/sample-data.md from the generator
	cargo run -q --release -p ef-seed -- --catalogue > docs/sample-data.md

web: ui           ## the interface in a browser, for development; prints its URL
	cargo run -q -p ef-web -- --ui crates/ef-ui/dist

web-fake: ui      ## the same, with a stand-in for Google: accounts and discovery with no real one
	cargo run -q -p ef-web -- --ui crates/ef-ui/dist --fake-google $(EMULATOR_HOST)

desktop: ui       ## the desktop app
	cargo run -q -p ef-desktop

desktop-check: ui ## drive the real desktop app through WebDriver (needs a seeded emulator)
	cargo build -q -p ef-desktop
	xvfb-run -a -s "-screen 0 1440x900x24" python3 dev/desktop_check.py $(TARGET_DIR)/debug/emberfield

bundle: ui        ## installers for this platform (run on each of Windows, macOS, Linux)
	cd crates/ef-desktop && cargo tauri build
