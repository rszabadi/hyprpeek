# make                               build it
# sudo make install                  for everybody, into /usr/local
# make install PREFIX=$HOME/.local   only for you
# make uninstall                     with the same PREFIX

PREFIX ?= /usr/local
ID := io.github.rszabadi.hyprpeek
BIN := $(DESTDIR)$(PREFIX)/bin
SHARE := $(DESTDIR)$(PREFIX)/share

.PHONY: all install uninstall

all:
	cargo build --release --locked

# It doesn't build: root may not have cargo, and would leave files behind that you can't delete.
install:
	install -Dm755 -t "$(BIN)" target/release/hyprpeek target/release/hyprpeek-window
	install -Dm644 -t "$(SHARE)/applications" packaging/$(ID).desktop
	sed -i "s|^Exec=.*|Exec=$(PREFIX)/bin/hyprpeek|" "$(SHARE)/applications/$(ID).desktop"
	install -Dm644 -t "$(SHARE)/metainfo" packaging/$(ID).metainfo.xml
	install -Dm644 -t "$(SHARE)/icons/hicolor/scalable/apps" packaging/$(ID).svg
	install -Dm644 -t "$(SHARE)/man/man1" packaging/hyprpeek.1
	install -Dm644 -t "$(SHARE)/licenses/hyprpeek" THIRD-PARTY.txt

uninstall:
	rm -f "$(BIN)/hyprpeek" "$(BIN)/hyprpeek-window"
	rm -f "$(SHARE)/applications/$(ID).desktop" "$(SHARE)/metainfo/$(ID).metainfo.xml"
	rm -f "$(SHARE)/icons/hicolor/scalable/apps/$(ID).svg" "$(SHARE)/man/man1/hyprpeek.1"
	rm -rf "$(SHARE)/licenses/hyprpeek"
