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

for required in ai-crt LICENSE README.md web systemd/ai-crt.service systemd/ai-crt.env.example; do
  if [ ! -e "$STAGE/$required" ]; then
    echo "stage directory is missing $required: $STAGE" >&2
    exit 1
  fi
done

STAGE_ABS="$(cd "$STAGE" && pwd)"
TOP="$(mktemp -d)"
trap 'rm -rf "$TOP"' EXIT
mkdir -p "$TOP/BUILD" "$TOP/BUILDROOT" "$TOP/RPMS" "$TOP/SOURCES" "$TOP/SPECS" "$TOP/SRPMS"

cat > "$TOP/SPECS/ai-crt.spec" <<EOF
Name: ai-crt
Version: ${VERSION}
Release: 1
Summary: Clean-room remote terminal and file-transfer gateway
License: Apache-2.0
URL: https://github.com/lucky95270/ai-crt
Requires: ca-certificates
Requires: curl
AutoReqProv: no
%global debug_package %{nil}
%global __strip /bin/true
%global __os_install_post %{nil}

%description
SSH2/Telnet/SFTP gateway with a browser terminal, saved session profiles,
pinned host keys, Prometheus metrics and an optional update feed client.

%install
mkdir -p %{buildroot}/usr/local/bin %{buildroot}/usr/share/ai-crt/web %{buildroot}/usr/share/doc/ai-crt %{buildroot}/usr/lib/systemd/system %{buildroot}/etc/ai-crt
install -m 0755 "${STAGE_ABS}/ai-crt" %{buildroot}/usr/local/bin/ai-crt
cp -R "${STAGE_ABS}/web/." %{buildroot}/usr/share/ai-crt/web/
install -m 0644 "${STAGE_ABS}/LICENSE" %{buildroot}/usr/share/doc/ai-crt/LICENSE
install -m 0644 "${STAGE_ABS}/README.md" %{buildroot}/usr/share/doc/ai-crt/README.md
install -m 0644 "${STAGE_ABS}/systemd/ai-crt.service" %{buildroot}/usr/lib/systemd/system/ai-crt.service
install -m 0644 "${STAGE_ABS}/systemd/ai-crt.env.example" %{buildroot}/etc/ai-crt/ai-crt.env.example

%files
/usr/local/bin/ai-crt
/usr/share/ai-crt
/usr/share/doc/ai-crt
/usr/lib/systemd/system/ai-crt.service
%config(noreplace) /etc/ai-crt/ai-crt.env.example
EOF

# --target selects the package architecture; a BuildArch tag in the spec would
# be rejected when the target differs from the build host.
rpmbuild --define "_topdir $TOP" --target "$RPM_ARCH" -bb "$TOP/SPECS/ai-crt.spec" >"$TOP/rpmbuild.log" 2>&1 || {
  cat "$TOP/rpmbuild.log" >&2
  exit 1
}
mkdir -p "$OUT"
cp "$TOP/RPMS/$RPM_ARCH"/ai-crt-"${VERSION}"-1*.rpm "$OUT/ai-crt_${VERSION}_linux_${ART_ARCH}.rpm"
echo "built $OUT/ai-crt_${VERSION}_linux_${ART_ARCH}.rpm"
