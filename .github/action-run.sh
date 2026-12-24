#!/usr/bin/env bash
#   .github/action-run.sh
# shellcheck disable=SC2154 # The step's environment sets every upper-case name.
set -euo pipefail

refuse() {
  echo "::error::$1" >&2
  exit 2
}

booleans=(
  dry-run:DRY_RUN default:DEFAULT demo:DEMO allow-ungreen:ALLOW_UNGREEN new:NEW
  for-launch:FOR_LAUNCH
)
for pair in "${booleans[@]}"; do
  variable="${pair#*:}"
  value="${!variable-}"
  [[ "${value}" == true || "${value}" == false ]] || refuse "input ${pair%%:*} is \"${value}\". Give true or false."
done

command="${COMMAND-}"
case "${command}" in
  upload | workshop | promote) ;;
  *) refuse "command is \"${command}\". Give upload, workshop or promote." ;;
esac

limited=(
  version:VERSION:upload default:DEFAULT:upload allow-ungreen:ALLOW_UNGREEN:upload
  "demo:DEMO:upload,promote" "dry-run:DRY_RUN:upload,workshop" new:NEW:workshop
  for-launch:FOR_LAUNCH:workshop visibility:VISIBILITY:workshop name:ITEM_NAME:workshop
  items:ITEMS:workshop content:CONTENT:workshop preview-image:PREVIEW_IMAGE:workshop
  title:TITLE:workshop description:DESCRIPTION:workshop change-note:CHANGE_NOTE:workshop
  build:BUILD:promote branch:BRANCH:promote
)
for limit in "${limited[@]}"; do
  IFS=: read -r input variable takers <<< "${limit}"
  value="${!variable-}"
  if [[ -n "${value}" && "${value}" != false && ",${takers}," != *",${command},"* ]]; then
    refuse "${input} is an input of command ${takers//,/ and }. Leave it out when command is ${command}."
  fi
done
if [[ "${command}" == promote ]]; then
  [[ -n "${BUILD-}" && -n "${BRANCH-}" ]] || refuse "command promote needs the inputs build and branch."
elif [[ -z "${STEAMSHIP_LOGIN-}" ]]; then
  refuse "command ${command} needs the input login. Give it the secret steamship ci set."
fi

arguments=("${command}")
[[ -z "${APP-}" ]] || arguments+=("${APP}")
[[ "${DRY_RUN}" != true ]] || arguments+=(--dry-run)
if [[ "${command}" == promote ]]; then
  [[ "${DEMO}" != true ]] || arguments+=(--demo)
  arguments+=(--build "${BUILD}" --branch "${BRANCH}")
elif [[ "${command}" == upload ]]; then
  [[ -z "${VERSION-}" ]] || arguments+=(--version "${VERSION}")
  [[ "${DEFAULT}" != true ]] || arguments+=(--default)
  [[ "${DEMO}" != true ]] || arguments+=(--demo)
  [[ "${ALLOW_UNGREEN}" != true ]] || arguments+=(--allow-ungreen)
else
  [[ "${NEW}" != true ]] || arguments+=(--new)
  [[ "${FOR_LAUNCH}" != true ]] || arguments+=(--for-launch)
  for pair in visibility:VISIBILITY name:ITEM_NAME items:ITEMS content:CONTENT \
    preview-image:PREVIEW_IMAGE title:TITLE description:DESCRIPTION change-note:CHANGE_NOTE; do
    variable="${pair#*:}"
    [[ -z "${!variable-}" ]] || arguments+=("--${pair%%:*}" "${!variable}")
  done
fi
exec "${STEAMSHIP}" "${arguments[@]}"
