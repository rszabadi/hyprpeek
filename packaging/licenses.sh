#!/bin/sh
# Writes THIRD-PARTY.txt, the licenses of the Rust libraries inside hyprpeek. Run it when Cargo.lock changes.
set -eu
export LC_ALL=C
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo fetch --locked --quiet
cargo tree --locked --target x86_64-unknown-linux-gnu -e normal,no-proc-macro --prefix none --no-dedupe \
  --format '{p}|{l}' | grep -v '^hyprpeek ' | sort -u > "$work/crates"

# Many have the very same text, so that is there only once.
while IFS='|' read -r crate license; do
  folder=$(echo "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$(echo "$crate" | sed 's/ v/-/')")
  text=$folder/LICENSE-MIT
  [ -f "$text" ] || text=$folder/LICENSE
  [ -f "$text" ] || { echo "no license text in $folder" >&2; exit 1; }
  sum=$(tr -d '\r' < "$text" | sha256sum | cut -c1-64)
  tr -d '\r' < "$text" > "$work/$sum.text"
  grep -qx "$sum" "$work/order" 2> /dev/null || echo "$sum" >> "$work/order"
  echo "$crate ($license)" >> "$work/$sum.crates"
done < "$work/crates"

{
  echo "hyprpeek contains these Rust libraries, used under the MIT license. It also contains parts of Rust's"
  echo "standard library, copyright The Rust Project contributors, under the same license."
  while read -r sum; do
    printf '\n%s\n\n' "--------------------------------------------------------------------------------"
    cat "$work/$sum.crates"
    echo
    cat "$work/$sum.text"
  done < "$work/order"
} > THIRD-PARTY.txt
