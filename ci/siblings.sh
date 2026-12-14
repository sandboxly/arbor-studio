#!/bin/sh
# Clones the repositories in ci/siblings.txt beside this one, at their pinned commits, where the
# path dependencies in Cargo.toml look for them. CI and the Release workflow run it before the
# build; locally the checkouts are already there.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
grep -v '^#' "$here/ci/siblings.txt" | while read -r path url commit; do
	[ -n "$path" ] || continue
	dest="$here/../$path"
	if [ -d "$dest/.git" ]; then
		echo "$path: already there, left alone"
		continue
	fi
	mkdir -p "$dest"
	git -C "$dest" init -q
	git -C "$dest" fetch -q --depth 1 "$url" "$commit"
	git -C "$dest" checkout -q FETCH_HEAD
	echo "$path: $url at $commit"
done
