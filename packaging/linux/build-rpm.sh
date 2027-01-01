#!/usr/bin/env bash
# Build an ai-crt .rpm package from a staged bundle (no compilation involved,
# so an aarch64 package can be produced on an x86_64 runner).
#
# Usage: packaging/linux/build-rpm.sh <version> <artifact-arch> <stage-dir> <output-dir>
set -euo pipefail

VERSION="${1:?version}"
ART_ARCH="${2:?architecture}"
STAGE="${3:?stage directory}"
OUT="${4:?output directory}"

case "$ART_ARCH" in
  x86_64) RPM_ARCH=x86_64 ;;
  aarch64) RPM_ARCH=aarch64 ;;
  *)
    echo "unsupported rpm architecture: $ART_ARCH" >&2
    exit 2
    ;;
esac

for required in ai-crt LICENSE README.md web systemd/ai-crt.service systemd/ai-crt.env.example desktop/ai-crt.desktop icons/icon-192.png icons/icon-512.png icons/icon.svg; do
  if [ ! -e "$STAGE/$required" ]; then
    echo "stage directory is missing $required: $STAGE" >&2
    exit 1
  fi
done

STAGE_ABS="$(cd "$STAGE" && pwd)"
TOP="$(mktemp -d)"
trap 'rm -rf "$TOP"' EXIT
mkdir -p "$TOP/BUILD" "$TOP/BUILDROOT" "$TOP/RPMS" "$TOP/SOURCES" "$TOP/SPECS" "$TOP/SRPMS"

AGENT_INSTALL=""
AGENT_FILE=""
if [ -f "$STAGE_ABS/ironrdp-agent" ]; then
  AGENT_INSTALL="install -m 0755 \"${STAGE_ABS}/ironrdp-agent\" %{buildroot}/usr/local/bin/ironrdp-agent"
  AGENT_FILE="/usr/local/bin/ironrdp-agent"
fi

cat > "$TOP/SPECS/ai-crt.spec" <<EOF
Name: ai-crt
Version: ${VERSION}
Release: 1
Summary: Clean-room remote terminal and file-transfer client/gateway
License: Apache-2.0
URL: https://github.com/lucky95270/ai-crt
Requires: ca-certificates
Requires: curl
AutoReqProv: no
%global debug_package %{nil}
%global __strip /bin/true
%global __os_install_post %{nil}

%description
SSH2/Telnet/SFTP/SCP/RDP remote terminal with a browser UI, saved session
profiles, pinned host keys, Prometheus metrics and automatic update checks.

%install
mkdir -p %{buildroot}/usr/local/bin %{buildroot}/usr/share/ai-crt/web %{buildroot}/usr/share/doc/ai-crt %{buildroot}/usr/lib/systemd/system %{buildroot}/etc/ai-crt %{buildroot}/usr/share/applications %{buildroot}/usr/share/icons/hicolor/192x192/apps %{buildroot}/usr/share/icons/hicolor/512x512/apps %{buildroot}/usr/share/icons/hicolor/scalable/apps
install -m 0755 "${STAGE_ABS}/ai-crt" %{buildroot}/usr/local/bin/ai-crt
${AGENT_INSTALL}
cp -R "${STAGE_ABS}/web/." %{buildroot}/usr/share/ai-crt/web/
install -m 0644 "${STAGE_ABS}/LICENSE" %{buildroot}/usr/share/doc/ai-crt/LICENSE
install -m 0644 "${STAGE_ABS}/README.md" %{buildroot}/usr/share/doc/ai-crt/README.md
install -m 0644 "${STAGE_ABS}/systemd/ai-crt.service" %{buildroot}/usr/lib/systemd/system/ai-crt.service
install -m 0644 "${STAGE_ABS}/systemd/ai-crt.env.example" %{buildroot}/etc/ai-crt/ai-crt.env
install -m 0644 "${STAGE_ABS}/desktop/ai-crt.desktop" %{buildroot}/usr/share/applications/ai-crt.desktop
install -m 0644 "${STAGE_ABS}/icons/icon-192.png" %{buildroot}/usr/share/icons/hicolor/192x192/apps/ai-crt.png
install -m 0644 "${STAGE_ABS}/icons/icon-512.png" %{buildroot}/usr/share/icons/hicolor/512x512/apps/ai-crt.png
install -m 0644 "${STAGE_ABS}/icons/icon.svg" %{buildroot}/usr/share/icons/hicolor/scalable/apps/ai-crt.svg

%files
/usr/local/bin/ai-crt
${AGENT_FILE}
/usr/share/ai-crt
/usr/share/doc/ai-crt
/usr/lib/systemd/system/ai-crt.service
/usr/share/applications/ai-crt.desktop
/usr/share/icons/hicolor
%config(noreplace) /etc/ai-crt/ai-crt.env
EOF

# --target selects the package architecture; a BuildArch tag in the spec would
# be rejected when the target differs from the build host.
rpmbuild --define "_topdir $TOP" --target "$RPM_ARCH" -bb "$TOP/SPECS/ai-crt.spec" >"$TOP/rpmbuild.log" 2>&1 || {
  cat "$TOP/rpmbuild.log" >&2
  exit 1
}
mkdir -p "$OUT"
cp "$TOP/RPMS/$RPM_ARCH"/ai-crt-"${VERSION}"-1*.rpm "$OUT/ai-crt-v${VERSION}-linux-${ART_ARCH}.rpm"
echo "built $OUT/ai-crt-v${VERSION}-linux-${ART_ARCH}.rpm"
