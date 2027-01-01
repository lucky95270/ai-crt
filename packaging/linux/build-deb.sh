#!/usr/bin/env bash
# Build an ai-crt .deb package from a staged bundle.
#
# Usage: packaging/linux/build-deb.sh <version> <artifact-arch> <stage-dir> <output-dir>
#   version       : package version without a leading "v" (e.g. 0.2.0)
#   artifact-arch : x86_64 | aarch64 (mapped to amd64 / arm64)
#   stage-dir     : directory containing ai-crt, web/, LICENSE, README.md, systemd/
#   output-dir    : directory that receives ai-crt_<version>_linux_<arch>.deb
set -euo pipefail

VERSION="${1:?version}"
ART_ARCH="${2:?architecture}"
STAGE="${3:?stage directory}"
OUT="${4:?output directory}"

case "$ART_ARCH" in
  x86_64 | amd64) DEB_ARCH=amd64 ;;
  aarch64 | arm64) DEB_ARCH=arm64 ;;
  *)
    echo "unsupported deb architecture: $ART_ARCH" >&2
    exit 2
    ;;
esac

for required in ai-crt LICENSE README.md web systemd/ai-crt.service systemd/ai-crt.env.example; do
  if [ ! -e "$STAGE/$required" ]; then
    echo "stage directory is missing $required: $STAGE" >&2
    exit 1
  fi
done

ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT

install -d "$ROOT/DEBIAN" "$ROOT/usr/local/bin" "$ROOT/usr/share/ai-crt/web" \
  "$ROOT/usr/share/doc/ai-crt" "$ROOT/lib/systemd/system" "$ROOT/etc/ai-crt"
install -m 0755 "$STAGE/ai-crt" "$ROOT/usr/local/bin/ai-crt"
cp -R "$STAGE/web/." "$ROOT/usr/share/ai-crt/web/"
install -m 0644 "$STAGE/LICENSE" "$ROOT/usr/share/doc/ai-crt/LICENSE"
install -m 0644 "$STAGE/README.md" "$ROOT/usr/share/doc/ai-crt/README.md"
install -m 0644 "$STAGE/systemd/ai-crt.service" "$ROOT/lib/systemd/system/ai-crt.service"
install -m 0644 "$STAGE/systemd/ai-crt.env.example" "$ROOT/etc/ai-crt/ai-crt.env.example"

cat > "$ROOT/DEBIAN/control" <<EOF
Package: ai-crt
Version: $VERSION
Section: net
Priority: optional
Architecture: $DEB_ARCH
Depends: ca-certificates, curl
Maintainer: lucky95270 <lucky95270@users.noreply.github.com>
Homepage: https://github.com/lucky95270/ai-crt
Description: Clean-room remote terminal and file-transfer gateway
 SSH2/Telnet/SFTP gateway with a browser terminal, saved session profiles,
 pinned host keys, Prometheus metrics and an optional update feed client.
EOF

mkdir -p "$OUT"
DEB_PATH="$OUT/ai-crt_${VERSION}_linux_${ART_ARCH}.deb"
if dpkg-deb --help 2>&1 | grep -q -- '--root-owner-group'; then
  dpkg-deb --root-owner-group --build "$ROOT" "$DEB_PATH"
else
  # Older dpkg (for example dpkg 1.18) lacks --root-owner-group.
  dpkg-deb --build "$ROOT" "$DEB_PATH"
fi
echo "built $DEB_PATH"
