#!/usr/bin/env bash
# Removes `libayatana-appindicator3-1` from a sotyware .deb's Depends.
#
# Tauri's CLI adds that dependency to every .deb of an app with the
# `tray-icon` feature (tauri-cli 2.12.4, `tauri_config_to_bundle_settings`;
# there is no setting to leave it out), but sotyware's Linux tray goes
# through `ksni` over D-Bus and the binary never loads the library
# (ADR-011, since `12a6185`). release.yml's Linux job runs this on the
# bundler's .deb before checking it, and before release-assemble.sh signs
# it, so the signature covers the changed package.
#
#   scripts/deb-drop-appindicator.sh <package.deb>
#
# Only the `control.tar.gz` member is rewritten, in place and in its
# position (dpkg needs debian-binary, control, data in that order); the
# `data.tar.gz` member, with the checked binary, stays byte for byte the
# same. Exits 1, changing nothing, if the package does not declare the
# dependency: then Tauri has stopped adding it and this step should go.
# Needs bash, ar (binutils), tar, gzip and dpkg-deb.
set -euo pipefail

DEP="libayatana-appindicator3-1"

if [ "$#" -ne 1 ]; then
  echo "usage: $0 <package.deb>" >&2
  exit 2
fi
deb="$(realpath "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

members="$(ar t "$deb")"
if [ "$members" != "$(printf 'debian-binary\ncontrol.tar.gz\ndata.tar.gz')" ]; then
  echo "deb-drop-appindicator: unexpected members in $deb: $(printf '%s' "$members" | paste -sd' ' -)" >&2
  exit 1
fi

depends="$(dpkg-deb -f "$deb" Depends)"
kept="$(printf '%s' "$depends" | tr ',' '\n' | sed 's/^ *//; s/ *$//' | grep -vx "$DEP" | paste -sd, - | sed 's/,/, /g')" || true
if [ "$kept" = "$depends" ]; then
  echo "deb-drop-appindicator: $deb does not depend on $DEP (Depends: $depends); Tauri no longer adds it, remove this step" >&2
  exit 1
fi

mkdir "$work/control"
(cd "$work" && ar x "$deb" control.tar.gz)
names=()
while IFS= read -r n; do names+=("$n"); done < <(tar -tzf "$work/control.tar.gz")
tar -xzf "$work/control.tar.gz" -C "$work/control"
control="$work/control/control"
# The line is `Depends: a, b, c` on one line, as the bundler writes it.
if [ "$(grep -c '^Depends:' "$control")" -ne 1 ]; then
  echo "deb-drop-appindicator: expected one Depends line in the control file" >&2
  exit 1
fi
touch -r "$control" "$work/stamp"
if [ -n "$kept" ]; then
  sed -i "s/^Depends: .*/Depends: $kept/" "$control"
else
  sed -i '/^Depends:/d' "$control"
fi
touch -r "$work/stamp" "$control"
# Same member names and order, root ownership, the bundler's timestamps.
tar --format=gnu --owner=0 --group=0 --numeric-owner -czf "$work/new-control.tar.gz" -C "$work/control" "${names[@]}"
mv "$work/new-control.tar.gz" "$work/control.tar.gz"

cp "$deb" "$work/new.deb"
(cd "$work" && ar r new.deb control.tar.gz)

# Checks before replacing the package.
if [ "$(ar t "$work/new.deb")" != "$members" ]; then
  echo "deb-drop-appindicator: the rewritten package has its members out of order" >&2
  exit 1
fi
if ! cmp -s <(ar p "$deb" data.tar.gz) <(ar p "$work/new.deb" data.tar.gz); then
  echo "deb-drop-appindicator: data.tar.gz changed" >&2
  exit 1
fi
now="$(dpkg-deb -f "$work/new.deb" Depends)"
if [ "$now" != "$kept" ]; then
  echo "deb-drop-appindicator: Depends is '$now', expected '$kept'" >&2
  exit 1
fi
mv "$work/new.deb" "$deb"
echo "deb-drop-appindicator: $(basename "$deb"): Depends: $now"
