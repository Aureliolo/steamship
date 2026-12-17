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
  upload) other=workshop ;;
  workshop) other=upload ;;
  *) refuse "command is \"${command}\". Give upload or workshop." ;;
esac

only_upload=(version:VERSION default:DEFAULT demo:DEMO allow-ungreen:ALLOW_UNGREEN)
only_workshop=(
  new:NEW for-launch:FOR_LAUNCH visibility:VISIBILITY name:ITEM_NAME items:ITEMS
  content:CONTENT preview-image:PREVIEW_IMAGE title:TITLE description:DESCRIPTION
  change-note:CHANGE_NOTE
)
if [[ "${command}" == upload ]]; then
  foreign=("${only_workshop[@]}")
else
  foreign=("${only_upload[@]}")
fi
for pair in "${foreign[@]}"; do
  variable="${pair#*:}"
  value="${!variable-}"
  if [[ -n "${value}" && "${value}" != false ]]; then
    refuse "${pair%%:*} is an input of command ${other}. Leave it out when command is ${command}."
  fi
done

arguments=("${command}")
[[ -z "${APP-}" ]] || arguments+=("${APP}")
[[ "${DRY_RUN}" != true ]] || arguments+=(--dry-run)
if [[ "${command}" == upload ]]; then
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
