.DEFAULT_GOAL := help
.PHONY: help build install check test crate-test fmt fmt-check clippy check-source-style check-dependency-direction feature-board ci clean cleanup-branches

CARGO ?= cargo
CARGO_TARGET_DIR ?= target
export CARGO_TARGET_DIR

# Override with a build-budget wrapper accepting `-- COMMAND ...` if needed.
BUILD_BUDGET ?= env
# `make cleanup-branches CONFIRM=1` removes what a plain run only lists.
CONFIRM ?=
BINARY := orbit-research
BIN_CRATE := orbit-research-cli
INSTALL_PROFILE ?= release
INSTALL_BIN_DIR ?= $(HOME)/.local/bin

ifeq ($(INSTALL_PROFILE),release)
INSTALL_CARGO_PROFILE := --release
INSTALL_TARGET_DIR := $(CARGO_TARGET_DIR)/release
else ifeq ($(INSTALL_PROFILE),debug)
INSTALL_CARGO_PROFILE :=
INSTALL_TARGET_DIR := $(CARGO_TARGET_DIR)/debug
else
$(error INSTALL_PROFILE must be release or debug)
endif

help:
	@echo "Orbit Research Make Targets"
	@echo ""
	@echo "  make build                       Build the Rust workspace"
	@echo "  make install                     Install the CLI (release; INSTALL_BIN_DIR overrides destination)"
	@echo "  make check                       Type-check the Rust workspace"
	@echo "  make test                        Run the complete required drop-in gate"
	@echo "  make crate-test                  Run Rust crate and CLI tests"
	@echo "  make fmt                         Format Rust code"
	@echo "  make fmt-check                   Check Rust formatting"
	@echo "  make clippy                      Lint every crate and target with warnings denied"
	@echo "  make check-source-style          Check names and layout, and the vendored standards"
	@echo "  make check-dependency-direction  Enforce the accepted crate graph"
	@echo "  make feature-board               Regenerate docs/design/FEATURES.md"
	@echo "  make ci                          Alias for the complete required gate"
	@echo "  make clean                       Clean Cargo build artifacts"
	@echo "  make cleanup-branches            List every worktree and local branch except the primary and invoking checkouts, main, agent-main and their checked-out branches; CONFIRM=1 saves uncommitted and ignored files, build output excepted, and force-removes them, keeping a worktree whose submodules hold unsaved work or that is locked, and any branch a kept worktree or an in-progress rebase or bisect holds; do not run on a host where an Orbit drain is in progress (DESTRUCTIVE)"

build:
	$(CARGO) build --workspace --locked --target-dir "$(CARGO_TARGET_DIR)"

install:
	$(BUILD_BUDGET) -- $(CARGO) build -p $(BIN_CRATE) $(INSTALL_CARGO_PROFILE)
	install -d "$(INSTALL_BIN_DIR)"
	install -m 755 "$(INSTALL_TARGET_DIR)/$(BINARY)" "$(INSTALL_BIN_DIR)/$(BINARY)"

check:
	$(CARGO) check --workspace --locked --target-dir "$(CARGO_TARGET_DIR)"

# Keep the gate sequential, including when a caller supplies make -j.
test:
	$(MAKE) fmt-check
	$(MAKE) clippy
	$(MAKE) check-source-style
	$(MAKE) crate-test
	$(MAKE) check-dependency-direction

crate-test:
	$(CARGO) test --workspace --locked --target-dir "$(CARGO_TARGET_DIR)"

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

# The CLI also denies `unwrap`; tests in the other crates still use it.
clippy:
	$(CARGO) clippy -p orbit-research-cli --all-targets --locked --no-deps --target-dir "$(CARGO_TARGET_DIR)" -- -D warnings
	$(CARGO) clippy --workspace --all-targets --locked --target-dir "$(CARGO_TARGET_DIR)" -- -D warnings -A clippy::unwrap_used

check-source-style:
	python3 scripts/check-singular-names.py
	sh docs/standards/check.sh

check-dependency-direction:
	./scripts/check-dependency-direction.sh --self-test

feature-board:
	python3 scripts/generate-feature-board.py

ci: test
	git diff --check

clean:
	$(CARGO) clean --target-dir "$(CARGO_TARGET_DIR)"

# The script is Canon's, byte for byte, and its tests are there: change it in
# Canon, then copy it here. Its departure from STD-03@3 §R29 is recorded in
# docs/design/research-workbench/4_decisions.md.
cleanup-branches:
ifeq ($(CONFIRM),1)
	./scripts/cleanup-branches.sh --confirm
else
	./scripts/cleanup-branches.sh
endif
