export TMPDIR := $(CURDIR)/.scratch

.PHONY: build install test lint check
PREFIX ?= $(HOME)/.local

build:
	mkdir -p "$(TMPDIR)" target/share
	cargo build --locked --release --bin atm
	cp -R share/atm target/share/

install: build
	mkdir -p "$(PREFIX)/bin" "$(PREFIX)/share"
	install -m 755 target/release/atm "$(PREFIX)/bin/atm.new"
	cp -R share/atm "$(PREFIX)/share/"
	mv -f "$(PREFIX)/bin/atm.new" "$(PREFIX)/bin/atm"

test:
	mkdir -p "$(TMPDIR)"
	scripts/test.sh

lint:
	mkdir -p "$(TMPDIR)"
	scripts/lint.sh

check: lint test
