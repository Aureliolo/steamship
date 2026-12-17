#!/usr/bin/env bash
set -euo pipefail
: "${SYSTEM:?}" "${VERSION:?}"

case "${SYSTEM}" in
  debian)
    export DEBIAN_FRONTEND=noninteractive
    deb="/packages/steamship_${VERSION}-1_amd64.deb"
    apt-get update
    apt-get install --yes --no-install-recommends lintian git
    lintian --fail-on error,warning --display-info "${deb}"
    apt-get purge --yes --autoremove ca-certificates
    rm -rf /etc/ssl/certs
    apt-get install --yes --no-install-recommends "${deb}"
    dpkg --verify steamship
    if [[ ! -f /etc/ssl/certs/ca-certificates.crt ]]; then
      echo "The package did not bring the certificates steamcmd checks Steam against." >&2
      exit 1
    fi
    zsh=/usr/share/zsh/vendor-completions/_steamship
    ;;
  fedora)
    rpm="/packages/steamship-${VERSION}-1.x86_64.rpm"
    # Cisco's codec repository is a server of its own that can fail on its own.
    dnf install --assumeyes --setopt=install_weak_deps=False \
      --disablerepo=fedora-cisco-openh264 rpmlint git-core
    rpmlint --strict --config /rpmlint.toml "${rpm}"
    dnf install --assumeyes --setopt=install_weak_deps=False --setopt=tsflags= "${rpm}"
    rpm --verify steamship
    zsh=/usr/share/zsh/site-functions/_steamship
    ;;
  *)
    echo "No package for ${SYSTEM}." >&2
    exit 2
    ;;
esac

said="$(steamship --version)"
test "${said}" = "steamship ${VERSION}"
for file in /usr/share/man/man1/steamship.1.gz /usr/share/man/man1/steamship-upload.1.gz \
  /usr/share/bash-completion/completions/steamship "${zsh}" \
  /usr/share/fish/vendor_completions.d/steamship.fish /usr/share/doc/steamship/README.md; do
  if [[ ! -f "${file}" ]]; then
    echo "The package installed no ${file}." >&2
    exit 1
  fi
done

cp -r /spacewar /tmp/spacewar
git -C /tmp/spacewar init --quiet
git -C /tmp/spacewar add .
git -C /tmp/spacewar -c user.name=packages -c user.email=packages@localhost commit --quiet \
  --message 'The scripts under test'

export STEAMSHIP_HOME=/tmp/steamship
steamship install
status=0
steamship upload /tmp/spacewar/steam/app_build.vdf --version packages --account anonymous --dry-run \
  2> /tmp/upload.txt || status=$?
cat /tmp/upload.txt
if [[ "${status}" -ne 1 ]] ||
  ! grep -q '^  ✗ Failed to initialize build on server (Access Denied)$' /tmp/upload.txt; then
  echo "The upload did not reach Steam's refusal; steamcmd's console:" >&2
  cat /tmp/steamship/apps/480/output/steamcmd.log >&2 || true
  exit 1
fi

if [[ "${SYSTEM}" == debian ]]; then
  apt-get remove --yes steamship
else
  dnf remove --assumeyes steamship
fi
test ! -e /usr/bin/steamship
