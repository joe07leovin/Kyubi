# Kyubi: Industrial Edge Collector, Tamper-Evident WAL & UNS Host
# Enforces rustup toolchain precedence over Homebrew system rustc.

SHELL := /bin/bash
export PATH := /opt/homebrew/opt/rustup/bin:$(HOME)/.cargo/bin:/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:$(PATH)

CARGO         ?= cargo
PYTHON        ?= python3
VENV_DIR      ?= $(HOME)/.cache/kyubi-demo-venv
VENV_PYTHON   := $(VENV_DIR)/bin/python
VENV_PIP      := $(VENV_DIR)/bin/pip

KYUBI_BIN     := $(CURDIR)/target/debug/kyubi
GATEWAY_BIN   := $(CURDIR)/target/debug/kyubi-gateway

DEMO_ROOT     ?= /tmp/kyubi-demos
WORKSPACE_DIR ?= $(DEMO_ROOT)/live-config/demo
CONFIG        ?= $(WORKSPACE_DIR)/channels.toml

PYTHONPATH_CONNECTORS := $(CURDIR)/connectors/python:$(CURDIR)/connectors/python-openmaint

.DEFAULT_GOAL := help

.PHONY: help build release install check fmt clippy test test-arch test-kat test-py \
        venv demo-live demo-handover demo-business demo-all \
        tui read gaps history verify model ontology status clean

help: ## Show available Make targets
	@awk 'BEGIN {FS = ":.*##"; printf "\n\033[1mKyubi Operational Makefile\033[0m\n\n"} \
		/^[a-zA-Z0-9_-]+:.*?##/ { printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2 } \
		/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) } ' $(MAKEFILE_LIST)
	@printf "\n"

##@ Build & Installation

build: ## Compile debug binaries (kyubi and kyubi-gateway)
	$(CARGO) build -p kyubi-bin -p kyubi-gateway

release: ## Compile optimized release binaries
	$(CARGO) build --release -p kyubi-bin -p kyubi-gateway

install: ## Install kyubi CLI binary into ~/.cargo/bin
	$(CARGO) install --path crates/kyubi-bin --locked --debug --force

venv: $(VENV_PYTHON) ## Create isolated Python venv for OPC UA simulator & Excel tools

$(VENV_PYTHON): tools/batch-demo/requirements.txt
	$(PYTHON) -m venv $(VENV_DIR)
	$(VENV_PIP) install --quiet --upgrade pip
	$(VENV_PIP) install --quiet -r tools/batch-demo/requirements.txt
	@touch $(VENV_PYTHON)

##@ Quality Gates & Verification

fmt: ## Check Rust formatting across workspace
	$(CARGO) fmt --all --check

clippy: ## Run Clippy with strict warnings-as-errors and OPC UA write bans
	$(CARGO) clippy --locked --all-targets --all-features -- -D warnings

test-arch: ## Verify hexagonal architecture boundaries (zero-I/O core, isolated adapters)
	$(CARGO) test --test architecture

test-kat: ## Run cross-language Python Known-Answer Tests (SHA-256 & CRC-32C parity)
	$(PYTHON) -I tools/kat/kat.py >/dev/null
	$(PYTHON) -I tools/business-kat.py >/dev/null
	@echo "✔ Known-Answer Tests (KAT & Business KAT): PASS"

test-py: ## Run Python business connector & openMAINT unit test suites
	PYTHONPATH=$(PYTHONPATH_CONNECTORS) $(PYTHON) -m unittest discover -s connectors/python/tests -v
	PYTHONPATH=$(PYTHONPATH_CONNECTORS) $(PYTHON) -m unittest discover -s connectors/python-openmaint/tests -v

test: test-arch test-kat test-py ## Run unit, architectural, KAT, and Python test suites (skips Docker-only tests)
	KYUBI_SKIP_DOCKER_TESTS=1 $(CARGO) test --workspace --exclude kyubi-connectors

check: fmt clippy test-arch test-kat test-py ## Fast pre-commit verification gate

##@ Live End-to-End Rehearsals (No Docker Required)

demo-live: build venv ## Run live OPC UA simulator -> WAL -> hot-reload mapping -> Mosquitto MQTT demo
	@rm -rf $(DEMO_ROOT)/live-config
	@mkdir -p $(DEMO_ROOT)
	$(VENV_PYTHON) tools/live-config-demo/rehearse.py $(DEMO_ROOT)/live-config \
		--binary $(KYUBI_BIN) \
		--python $(VENV_PYTHON) \
		--check-operations

demo-handover: build venv ## Run zero-downtime OPC UA source worker handover & rollback demo
	@rm -rf $(DEMO_ROOT)/source-handover
	@mkdir -p $(DEMO_ROOT)
	$(VENV_PYTHON) tools/source-handover-demo/rehearse.py $(DEMO_ROOT)/source-handover \
		--binary $(KYUBI_BIN) \
		--python $(VENV_PYTHON)

demo-business: build ## Run loopback CMMS business observation ingress & crash-recovery demo
	@rm -rf $(DEMO_ROOT)/business
	@mkdir -p $(DEMO_ROOT)
	$(PYTHON) tools/business-demo/rehearse.py \
		--binary $(KYUBI_BIN) \
		--folder $(DEMO_ROOT)/business

demo-all: demo-live demo-handover demo-business ## Run all three live end-to-end rehearsals sequentially

##@ Interactive Workspace & Inspection (Uses WORKSPACE_DIR from demo-live)

$(CONFIG):
	@$(MAKE) demo-live

tui: build $(CONFIG) ## Launch interactive 3-tab Terminal UI (Configure / Operate / Inspect)
	$(KYUBI_BIN) --config $(CONFIG) open

read: build $(CONFIG) ## Read the newest 25 sealed records from the WAL
	$(KYUBI_BIN) --config $(CONFIG) read --last 25

gaps: build $(CONFIG) ## Read only explicit DataGap records from the WAL
	$(KYUBI_BIN) --config $(CONFIG) read --gaps --last 20

history: build $(CONFIG) ## Show the sealed mapping import audit trail
	$(KYUBI_BIN) --config $(CONFIG) read --mapping-history

verify: build $(CONFIG) ## Verify the cryptographic SHA-256 hash chain of the WAL
	$(KYUBI_BIN) --config $(CONFIG) verify

model: build $(CONFIG) ## Display the approved ISA-95 plant equipment tree
	$(KYUBI_BIN) --config $(CONFIG) model show

ontology: build $(CONFIG) ## Display the ONT-001 industrial machine classes and rules
	$(KYUBI_BIN) --config $(CONFIG) ontology show

status: build $(CONFIG) ## Show operational metrics snapshot (WAL latency, PUBACK latency, link states)
	$(KYUBI_BIN) --config $(CONFIG) status

clean: ## Remove temporary demo workspaces (preserves cargo target cache)
	rm -rf $(DEMO_ROOT)

