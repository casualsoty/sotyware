#!/usr/bin/env bash
# Builds the account service for a NAS (ADR-080) into <out>:
#   sotyware-server_<v>_docker_amd64.tar.gz  the image to import once
#   sotyware-server_<v>_linux_x86_64         the package the app sends later
#   compose.yaml                             the project to create on the NAS
# release.yml runs it for every release; it needs only Docker.
#
#   server/nas/build.sh <out>
set -euo pipefail
[ "$#" -eq 1 ] || { echo "usage: $0 <out>" >&2; exit 2; }
out="$1"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
v="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$root/package.json")"
[ -n "$v" ] || { echo "build.sh: no version in package.json" >&2; exit 1; }
mkdir -p "$out"

# No attestations: older importers do not know the extra manifest.
build=(docker build --platform linux/amd64 --provenance=false --sbom=false -f "$here/Dockerfile")
"${build[@]}" --target package --output "type=local,dest=$out" "$root"
mv "$out/sotyware-server" "$out/sotyware-server_${v}_linux_x86_64"
"${build[@]}" -t sotyware-server:nas "$root"
docker save sotyware-server:nas | gzip -9 > "$out/sotyware-server_${v}_docker_amd64.tar.gz"
cp "$here/compose.yaml" "$out/compose.yaml"
ls -l "$out"
