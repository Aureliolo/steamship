#!/usr/bin/env bash
set -euo pipefail

for argument in "$@"; do
  echo "arg ${argument}"
done
echo "account ${STEAMSHIP_ACCOUNT-}"
echo "home ${STEAMSHIP_HOME-}"
if [[ "${STEAMSHIP_LOGIN-}" == "${WANT_LOGIN-}" ]]; then
  echo "login matches"
else
  echo "login differs"
fi
if [[ "${STEAMSHIP_WEB_API_KEY-}" == "${WANT_KEY-}" ]]; then
  echo "key matches"
else
  echo "key differs"
fi
exit "${FAKE_EXIT:-0}"
